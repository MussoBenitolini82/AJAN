//! Zamanlanmış işler (`/zamanla`): "her cuma 18:00'de indirilenleri düzenle".
//! İşin metni aynen saklanır; zamanı gelince kullanıcı yazmış gibi çalıştırıcıya verilir.
//! Kayıtlar `%LOCALAPPDATA%\Ajan\zamanlanmis.json` dosyasındadır. Tetik, iş çalışmadan önce
//! kilit altında dosyadan düşülür: iki süreç aynı tetiği alamaz, çökme işi yineletmez.

use crate::sabah::{gun_no, gunden_tarih};
use guvenlik::fold;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const YOKLAMA: Duration = Duration::from_secs(2);
const UYKU_DILIMI: Duration = Duration::from_millis(200);
/// Bilgisayar kapalıyken kaçan iş bundan eskiyse çalışmaz.
const EN_GEC: u64 = 2 * 3600;
const EN_KISA_DK: u32 = 5;
const EN_UZUN_DK: u32 = 7 * 1440;
const EN_COK_IS: usize = 50;
const EN_UZUN_KOMUT: usize = 500;
const GUN: i64 = 86_400;
/// Kaçan tek seferlik iş listede bu kadar görünür.
const KACAN_SAKLA: u64 = 7 * GUN as u64;
const ORNEK: &str = "Örnek: `/zamanla her cuma 18:00'de indirilenleri düzenle`";

const GUNLER: [(&str, &str); 7] = [
    ("pazartesi", "Pazartesi"), ("sali", "Salı"), ("carsamba", "Çarşamba"), ("persembe", "Perşembe"),
    ("cuma", "Cuma"), ("cumartesi", "Cumartesi"), ("pazar", "Pazar"),
];
const AYLAR: [&str; 12] = [
    "Ocak", "Şubat", "Mart", "Nisan", "Mayıs", "Haziran", "Temmuz", "Ağustos", "Eylül", "Ekim", "Kasım", "Aralık",
];

static DOSYA_KILIDI: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tur", rename_all = "snake_case")]
pub enum Kural {
    Bir,
    /// `gunler`: bit 0 pazartesi. `dk`: gece yarısından bu yana dakika (yerel saat).
    Haftalik { gunler: u8, dk: u32 },
    /// Kısa aylarda ayın son günü.
    Aylik { gun: u32, dk: u32 },
    Aralik { dk: u32 },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Is {
    pub id: u64,
    pub kural: Kural,
    /// Kullanıcının yazdığı iş, aynen.
    pub komut: String,
    pub sonraki: u64,
    /// En son çalışan tetik; saat geri alınırsa aynı tetik yinelenmesin.
    #[serde(default)]
    pub son: Option<u64>,
    #[serde(default)]
    pub durdu: bool,
    /// Zamanında çalışamadığı için durdu; kullanıcının durdurduğundan ayrı gösterilir.
    #[serde(default)]
    pub kacti: bool,
}

impl Is {
    fn gecerli(&self) -> bool {
        let kural = match self.kural {
            Kural::Bir => true,
            Kural::Haftalik { gunler, dk } => (1..128).contains(&gunler) && dk < 1440,
            Kural::Aylik { gun, dk } => (1..=31).contains(&gun) && dk < 1440,
            Kural::Aralik { dk } => (EN_KISA_DK..=EN_UZUN_DK).contains(&dk),
        };
        kural && self.sonraki < 1 << 40 && komut_denetle(&self.komut).is_ok()
    }
}

// ---------------------------------------------------------------------------
// Saat
// ---------------------------------------------------------------------------

/// Verilen anda yerel saatin UTC'den farkı (saniye); yaz saati buradan gelir.
type Fark<'a> = &'a dyn Fn(i64) -> i64;

fn simdi_unix() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

#[cfg(windows)]
fn yerel_fark(unix: i64) -> i64 {
    #[repr(C)]
    #[derive(Default)]
    struct Saat {
        yil: u16, ay: u16, hafta_gunu: u16, gun: u16, saat: u16, dakika: u16, saniye: u16, ms: u16,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn SystemTimeToTzSpecificLocalTime(bolge: *const std::ffi::c_void, utc: *const std::ffi::c_void, yerel: *mut std::ffi::c_void) -> i32;
    }
    let (y, a, g) = gunden_tarih(unix.div_euclid(GUN));
    let s = unix.rem_euclid(GUN);
    let utc = Saat {
        yil: y as u16, ay: a as u16, gun: g as u16,
        saat: (s / 3600) as u16, dakika: (s / 60 % 60) as u16, saniye: (s % 60) as u16,
        ..Saat::default()
    };
    let mut l = Saat::default();
    if unsafe { SystemTimeToTzSpecificLocalTime(std::ptr::null(), (&raw const utc).cast(), (&raw mut l).cast()) } == 0 {
        return 0;
    }
    let yerel = gun_no((l.yil as i32, l.ay as u32, l.gun as u32)) * GUN
        + l.saat as i64 * 3600 + l.dakika as i64 * 60 + l.saniye as i64;
    yerel - unix
}

#[cfg(not(windows))]
fn yerel_fark(unix: i64) -> i64 {
    #[repr(C)]
    struct Tm {
        alanlar: [i32; 9],
        gmtoff: std::ffi::c_long,
        bolge: *const std::ffi::c_char,
    }
    extern "C" {
        fn localtime_r(t: *const i64, sonuc: *mut Tm) -> *mut Tm;
    }
    let mut tm = Tm { alanlar: [0; 9], gmtoff: 0, bolge: std::ptr::null() };
    if unsafe { localtime_r(&unix, &mut tm) }.is_null() { 0 } else { tm.gmtoff as i64 }
}

/// Yerel gün ve dakikanın unix karşılığı. Yaz saatinde iki kez yaşanan saatin ilki alınır;
/// atlanan saat bir saat ileri kayar.
fn unix_yap(gun: i64, dk: u32, fark: Fark) -> i64 {
    let y = gun * GUN + dk as i64 * 60;
    let (once, sonra) = (y - fark(y - GUN), y - fark(y + GUN));
    let (a, b) = (once.min(sonra), once.max(sonra));
    [a, b].into_iter().find(|u| u + fark(*u) == y).unwrap_or(once)
}

fn yerel_gun(unix: i64, fark: Fark) -> i64 {
    (unix + fark(unix)).div_euclid(GUN)
}

fn hafta_gunu(gun: i64) -> usize {
    (gun + 3).rem_euclid(7) as usize
}

/// `taban`dan sonraki ilk tetik. `onceki`: aralıklı işlerin ritmi bozulmasın diye.
fn ileri(kural: Kural, onceki: u64, taban: u64, fark: Fark) -> u64 {
    let t = taban as i64;
    let bugun = yerel_gun(t, fark);
    match kural {
        Kural::Bir => onceki,
        Kural::Aralik { dk } => {
            let adim = dk as u64 * 60;
            if onceki > taban {
                // Saat geri alındıysa iş günlerce beklemesin.
                onceki.min(taban + adim)
            } else {
                onceki + ((taban - onceki) / adim + 1) * adim
            }
        }
        Kural::Haftalik { gunler, dk } => (bugun..=bugun + 8)
            .filter(|g| gunler >> hafta_gunu(*g) & 1 == 1)
            .map(|g| unix_yap(g, dk, fark))
            .find(|u| *u > t)
            .unwrap_or(t + 7 * GUN) as u64,
        Kural::Aylik { gun, dk } => {
            let (y, a, _) = gunden_tarih(bugun);
            (0..4)
                .map(|i| {
                    let ay = |n: u32| gun_no((y + ((a - 1 + n) / 12) as i32, (a - 1 + n) % 12 + 1, 1));
                    unix_yap((ay(i) + gun as i64 - 1).min(ay(i + 1) - 1), dk, fark)
                })
                .find(|u| *u > t)
                .unwrap_or(t + 31 * GUN) as u64
        }
    }
}

/// Listeyi `simdi`ye getirir; çalışacak işleri döndürür. Değişiklik yazılmadan iş çalıştırılmaz.
fn guncelle(liste: &mut Vec<Is>, simdi: u64, fark: Fark) -> (bool, Vec<Is>) {
    let (eski, mut calisacak) = (liste.clone(), Vec::new());
    liste.retain_mut(|i| {
        if i.durdu {
            return i.kural != Kural::Bir || i.sonraki + KACAN_SAKLA > simdi;
        }
        if i.sonraki <= simdi {
            let taze = simdi - i.sonraki <= EN_GEC;
            if taze {
                i.son = Some(i.sonraki);
                calisacak.push(i.clone());
            }
            if i.kural == Kural::Bir {
                (i.durdu, i.kacti) = (true, true);
                return !taze;
            }
            i.sonraki = ileri(i.kural, i.sonraki, simdi, fark);
        } else {
            // Saat ya da saat dilimi değiştiyse sıradaki zaman yeniden bulunur. Çok ilerideki
            // `son`, yanlış kurulmuş saatten kalmıştır.
            let son = i.son.filter(|s| *s < simdi + 2 * GUN as u64).unwrap_or(0);
            // Aralıklı işte yinelenecek bir saat yok; geri alınan saati beklemesin.
            let taban = if matches!(i.kural, Kural::Aralik { .. }) { simdi } else { simdi.max(son) };
            i.sonraki = ileri(i.kural, i.sonraki, taban, fark);
        }
        true
    });
    calisacak.sort_by_key(|i| (i.sonraki, i.id));
    (*liste != eski, calisacak)
}

// ---------------------------------------------------------------------------
// Dosya
// ---------------------------------------------------------------------------

fn dosya_yolu() -> Option<PathBuf> {
    crate::veri_klasoru_yolu().map(|d| d.join("Ajan").join("zamanlanmis.json"))
}

fn yukle(yol: &Path) -> Result<Vec<Is>, String> {
    let mut v: Vec<Is> = crate::dosya::json_liste(yol)?;
    let mut gorulen = std::collections::HashSet::new();
    let ham = v.len();
    v.retain(|i| i.gecerli() && gorulen.insert(i.id));
    v.truncate(EN_COK_IS);
    if v.len() < ham {
        // Elenen kayitlar sonraki yazmada silinir; asli elde kalsin.
        let _ = crate::dosya::bozugu_sakla(yol);
    }
    Ok(v)
}

fn kaydet(yol: &Path, liste: &[Is]) -> Result<(), String> {
    let veri = serde_json::to_string_pretty(liste).map_err(|e| e.to_string())?;
    crate::dosya::atomik_yaz(yol, veri).map_err(|e| format!("Zamanlanmış işler kaydedilemedi: {e}"))
}

/// Kilit altında oku, değiştir, yaz.
fn degistir<T>(yol: &Path, f: impl FnOnce(&mut Vec<Is>) -> Result<T, String>) -> Result<T, String> {
    let _k = DOSYA_KILIDI.lock().unwrap_or_else(|e| e.into_inner());
    // Kilitsiz devam edilmez: iki süreç aynı tetiği alabilirdi.
    let _s = crate::dosya::kilitle(yol).ok_or("Zamanlanmış işler dosyası şu an kullanılamıyor.")?;
    let mut liste = yukle(yol)?;
    let r = f(&mut liste)?;
    kaydet(yol, &liste)?;
    Ok(r)
}

fn tetikleri_al(yol: &Path, simdi: u64, fark: Fark) -> Vec<Is> {
    let Ok(b) = std::fs::read(yol) else { return Vec::new() };
    // Çoğu yoklamada değişiklik yoktur: kilit alınmaz, diske yazılmaz.
    if let Ok(mut v) = serde_json::from_slice::<Vec<Is>>(&b) {
        if v.iter().all(Is::gecerli) && !guncelle(&mut v, simdi, fark).0 {
            return Vec::new();
        }
    }
    degistir(yol, |v| Ok(guncelle(v, simdi, fark).1)).unwrap_or_default()
}

// ---------------------------------------------------------------------------
// Arka plan
// ---------------------------------------------------------------------------

/// Zamanı gelen işleri çalıştırıcıya veren iş parçacığı; bırakılınca durur.
pub struct Zamanlayici {
    dur: Arc<AtomicBool>,
}

impl Zamanlayici {
    /// `calistir` işi başlatıp dönmelidir: dönene kadar sıradaki iş bekler.
    pub fn baslat(calistir: Arc<dyn Fn(&Is) + Send + Sync>) -> Self {
        match dosya_yolu() {
            Some(y) => Self::baslat_kosulla(y, calistir, crate::kilit::arka_plan_gorevlisi),
            None => Self { dur: Arc::default() },
        }
    }

    fn baslat_kosulla(yol: PathBuf, calistir: Arc<dyn Fn(&Is) + Send + Sync>, gorevli: fn() -> bool) -> Self {
        let dur = Arc::new(AtomicBool::new(false));
        let d = dur.clone();
        let _ = std::thread::Builder::new().name("zamanlayici".into()).spawn(move || {
            while !d.load(Ordering::Relaxed) {
                if gorevli() {
                    for i in tetikleri_al(&yol, simdi_unix(), &yerel_fark) {
                        // Bir işin çökmesi öbür işleri susturmasın.
                        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| calistir(&i)));
                    }
                }
                for _ in 0..YOKLAMA.as_millis() / UYKU_DILIMI.as_millis() {
                    if d.load(Ordering::Relaxed) {
                        return;
                    }
                    std::thread::sleep(UYKU_DILIMI);
                }
            }
        });
        Self { dur }
    }
}

impl Drop for Zamanlayici {
    fn drop(&mut self) {
        self.dur.store(true, Ordering::SeqCst);
    }
}

// ---------------------------------------------------------------------------
// Zaman cümlesi
// ---------------------------------------------------------------------------

/// Sözcüğün sade hali ve özgün metindeki yeri.
struct Soz {
    sade: String,
    bas: usize,
    son: usize,
}

fn ayir(metin: &str) -> Vec<Soz> {
    metin
        .split_whitespace()
        .filter_map(|h| {
            let bas = h.as_ptr() as usize - metin.as_ptr() as usize;
            let sade = fold(h.trim_end_matches([',', '.', '!', '?', ';', '…'])).replace('’', "'");
            (!sade.is_empty()).then_some(Soz { sade, bas, son: bas + h.len() })
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ne {
    Hafta(u8),
    Ay(u32),
    /// `true`: saat başına hizalı.
    Aralik(u32, bool),
    /// Bir kez: bugünden bu kadar gün sonra.
    Gun(i64),
    HaftaGunu(usize),
    Sonra(u32),
    /// Yalnız saat söylendi: ilk gelen o saat.
    Siradaki,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Dilim {
    Sabah,
    Ogle,
    OgledenSonra,
    Aksam,
    Gece,
}

#[derive(Debug, Clone, Copy)]
struct Zaman {
    ne: Ne,
    dilim: Option<Dilim>,
    dk: Option<u32>,
    /// Zamanın bittiği sözcük.
    son: usize,
    /// Yalın "18:00" değil, "18:00'de" ya da "saat 18".
    ekli: bool,
}

const BULUNMA: [&str; 4] = ["da", "de", "ta", "te"];
const SAYILAR: [&str; 12] = ["bir", "iki", "uc", "dort", "bes", "alti", "yedi", "sekiz", "dokuz", "on", "onbir", "oniki"];

/// "9'da", "9da", "dokuzda" -> (9, "da"); ek yoksa boş.
fn sayi_ek(s: &str) -> Option<(u32, &str)> {
    let r = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
    if r > 0 {
        return Some((s[..r].parse().ok()?, s[r..].trim_start_matches('\'')));
    }
    SAYILAR.iter().enumerate().rev().find_map(|(i, y)| {
        let ek = s.strip_prefix(y)?.trim_start_matches('\'');
        (ek.is_empty() || BULUNMA.contains(&ek)).then_some((i as u32 + 1, ek))
    })
}

/// `t[i]`de saat varsa (dakika, bittiği yer, ekli mi).
fn saat_coz(t: &[&str], mut i: usize) -> Option<(u32, usize, bool)> {
    let saatli = t.get(i) == Some(&"saat");
    i += saatli as usize;
    let s = *t.get(i)?;
    let ayri_ek = |j: usize| t.get(j).is_some_and(|x| BULUNMA.contains(x));
    let (govde, ek) = s.split_once('\'').unwrap_or_else(|| {
        let r = s.rfind(|c: char| c.is_ascii_digit()).map_or(s.len(), |r| r + 1);
        s.split_at(r)
    });
    if let Some((a, b)) = govde.split_once([':', '.']) {
        let (sa, dk) = (a.parse::<u32>().ok()?, b.parse::<u32>().ok()?);
        if b.len() != 2 || sa > 23 || dk > 59 || !(ek.is_empty() || BULUNMA.contains(&ek)) {
            return None;
        }
        let ayri = ek.is_empty() && ayri_ek(i + 1);
        return Some((sa * 60 + dk, i + 1 + ayri as usize, saatli || ayri || !ek.is_empty()));
    }
    let (mut n, mut ek) = sayi_ek(s)?;
    if n == 10 && ek.is_empty() && s == "on" {
        if let Some((k, e)) = t.get(i + 1).filter(|x| !x.starts_with(|c: char| c.is_ascii_digit())).and_then(|x| sayi_ek(x)).filter(|(k, _)| *k < 10) {
            (n, ek, i) = (10 + k, e, i + 1);
        }
    }
    i += 1;
    let mut dk = 0;
    let mut ekli = saatli || BULUNMA.contains(&ek);
    if ek.is_empty() {
        match t.get(i) {
            Some(&"bucukta") => (dk, i, ekli) = (30, i + 1, true),
            Some(&"bucuk") if saatli => (dk, i) = (30, i + 1),
            _ if ayri_ek(i) => (i, ekli) = (i + 1, true),
            _ => {}
        }
    } else if !BULUNMA.contains(&ek) {
        return None;
    }
    // Yalın sayı saat değildir: "her gün 3 site aç".
    (n < 24 && ekli).then_some((n * 60 + dk, i, true))
}

fn dilim_coz(t: &[&str], i: usize) -> Option<(Dilim, usize)> {
    Some(match *t.get(i)? {
        "sabah" | "sabahlari" | "sabahleyin" => (Dilim::Sabah, i + 1),
        "ogleden" if t.get(i + 1) == Some(&"sonra") => (Dilim::OgledenSonra, i + 2),
        "ogle" | "oglen" | "ogleyin" => (Dilim::Ogle, i + 1),
        "aksam" | "aksamlari" => (Dilim::Aksam, i + 1),
        "gece" | "geceleri" => (Dilim::Gece, i + 1),
        _ => return None,
    })
}

fn gun_adi(s: &str) -> Option<usize> {
    GUNLER.iter().position(|(g, _)| *g == s)
}

/// "cumaları", "pazartesileri"
fn gun_cogul(s: &str) -> Option<usize> {
    gun_adi(s.strip_suffix("lari").or_else(|| s.strip_suffix("leri"))?)
}

/// "her" ile başlamayan yineleme ya da tek seferlik gün; dilim de burada alınabilir.
fn gun_coz(t: &[&str], i: usize) -> Option<(Ne, Option<Dilim>, usize)> {
    let s = |j: usize| t.get(i + j).copied().unwrap_or_default();
    let birim = |x: &str| match x.replace('\'', "").as_str() {
        "dakikada" | "dkda" => Some(1),
        "saatte" => Some(60),
        _ => None,
    };
    // "her" varsa atlanır; "2 saatte bir" onsuz da yinelemedir.
    let h = (s(0) == "her") as usize;
    if s(h) == "yarim" && s(h + 1) == "saatte" && s(h + 2) == "bir" {
        return Some((Ne::Aralik(30, false), None, i + h + 3));
    }
    if let (Some((n, "")), Some(b), "bir") = (sayi_ek(s(h)), birim(s(h + 1)), s(h + 2)) {
        return Some((Ne::Aralik(n.saturating_mul(b), false), None, i + h + 3));
    }
    let hafta = |j: usize| match (s(j), s(j + 1)) {
        ("haftaici", _) => Some((31, j + 1)),
        ("hafta", "ici" | "icleri") => Some((31, j + 2)),
        ("haftasonu", _) if h == 1 => Some((96, j + 1)),
        ("hafta", "sonu") if h == 1 => Some((96, j + 2)),
        ("hafta", "sonlari") => Some((96, j + 2)),
        _ => None,
    };
    if let Some((m, mut j)) = hafta(h) {
        if s(j) == "her" && s(j + 1) == "gun" {
            j += 2;
        }
        return Some((Ne::Hafta(m), None, i + j));
    }
    if h == 1 {
        if s(1) == "saat" && matches!(s(2), "basi" | "basinda") {
            return Some((Ne::Aralik(60, true), None, i + 3));
        }
        if s(1) == "saat" && saat_coz(t, i + 1).is_none() {
            return Some((Ne::Aralik(60, false), None, i + 2));
        }
        if s(1) == "ayin" {
            let gunlu = |j: usize| i + j + matches!(s(j), "gunu" | "gununde") as usize;
            if s(2) == "son" && matches!(s(3), "gunu" | "gununde") {
                return Some((Ne::Ay(31), None, i + 4));
            }
            let g = match s(2) {
                "birinde" => 1,
                "besinde" => 5,
                "onunda" => 10,
                x => {
                    let (n, ek) = sayi_ek(x)?;
                    let sirali = ek.is_empty() || ["i", "u", "si", "inde", "unda", "unde", "sinda", "sinde", "inda"].contains(&ek);
                    (sirali && x.starts_with(|c: char| c.is_ascii_digit()) && (1..=31).contains(&n)).then_some(n)?
                }
            };
            return Some((Ne::Ay(g), None, gunlu(3)));
        }
        if s(1) == "gun" {
            return Some((Ne::Hafta(127), None, i + 2));
        }
        if let Some((d, j)) = dilim_coz(t, i + 1) {
            return Some((Ne::Hafta(127), Some(d), j));
        }
        let mut j = 1 + (s(1) == "hafta") as usize;
        let mut m = 0u8;
        while let Some(g) = gun_adi(s(j)) {
            m |= 1 << g;
            j += 1;
            if s(j) == "ve" && gun_adi(s(j + 1)).is_some() {
                j += 1;
            }
        }
        j += matches!(s(j), "gunu" | "gunleri") as usize;
        return (m != 0).then_some((Ne::Hafta(m), None, i + j));
    }
    if s(0) == "hergun" {
        return Some((Ne::Hafta(127), None, i + 1));
    }
    if matches!(s(0), "sabahlari" | "aksamlari" | "geceleri") {
        return dilim_coz(t, i).map(|(d, j)| (Ne::Hafta(127), Some(d), j));
    }
    if let Some(g) = gun_cogul(s(0)) {
        return Some((Ne::Hafta(1 << g), None, i + 1));
    }
    if let Some(g) = gun_adi(s(0)) {
        return Some(match s(1) {
            "gunleri" => (Ne::Hafta(1 << g), None, i + 2),
            "gunu" => (Ne::HaftaGunu(g), None, i + 2),
            _ => (Ne::HaftaGunu(g), None, i + 1),
        });
    }
    match (s(0), s(1)) {
        ("yarin", _) => return Some((Ne::Gun(1), None, i + 1)),
        ("bugun", _) => return Some((Ne::Gun(0), None, i + 1)),
        ("bu", "sabah" | "aksam" | "ogle" | "oglen") => return Some((Ne::Gun(0), None, i + 1)),
        ("bu", "gece") => return Some((Ne::Siradaki, None, i + 1)),
        ("yarim", "saat") if s(2) == "sonra" => return Some((Ne::Sonra(30), None, i + 3)),
        _ => {}
    }
    let carpan = match s(1) {
        "dakika" | "dk" => 1,
        "saat" => 60,
        _ => 0,
    };
    match sayi_ek(s(0)) {
        Some((n, "")) if n > 0 && carpan > 0 && s(2) == "sonra" => Some((Ne::Sonra(n.saturating_mul(carpan)), None, i + 3)),
        _ => None,
    }
}

fn zaman_coz(t: &[&str], i: usize) -> Option<Zaman> {
    let gun = gun_coz(t, i);
    let (ne, mut dilim, mut j) = gun.unwrap_or((Ne::Siradaki, None, i));
    if matches!(ne, Ne::Aralik(..) | Ne::Sonra(_)) {
        return Some(Zaman { ne, dilim: None, dk: None, son: j, ekli: true });
    }
    if dilim.is_none() {
        if let Some((d, k)) = dilim_coz(t, j) {
            (dilim, j) = (Some(d), k);
        }
    }
    match saat_coz(t, j) {
        Some((dk, k, ekli)) => Some(Zaman { ne, dilim, dk: Some(dilime_gore(dilim, dk)), son: k, ekli }),
        None => gun.map(|_| Zaman { ne, dilim, dk: None, son: j, ekli: false }),
    }
}

/// "akşam 8" -> 20:00
fn dilime_gore(d: Option<Dilim>, dk: u32) -> u32 {
    let saat = dk / 60;
    match d {
        Some(Dilim::Aksam) if (4..12).contains(&saat) => dk + 720,
        Some(Dilim::Gece) if (8..12).contains(&saat) => dk + 720,
        Some(Dilim::Gece | Dilim::Aksam) if saat == 12 => dk - 720,
        Some(Dilim::OgledenSonra) if (1..8).contains(&saat) => dk + 720,
        Some(Dilim::Ogle) if (1..4).contains(&saat) => dk + 720,
        _ => dk,
    }
}

/// "cuma gece 12'de", "cuma gece 2'de": cumayı cumartesiye bağlayan gece, takvimde ertesi gün.
/// `Siradaki` ve "her gece" bir gün adı taşımaz, kaymaz.
fn geceyi_kaydir(ne: Ne) -> Result<Ne, String> {
    Ok(match ne {
        Ne::Hafta(m) => Ne::Hafta((m << 1 | m >> 6) & 127),
        Ne::HaftaGunu(g) => Ne::HaftaGunu((g + 1) % 7),
        Ne::Ay(31) => Ne::Ay(1),
        // Ertesi gün aya göre değişir: 28 Şubat'ın ertesi 1 Mart'tır.
        Ne::Ay(28..=30) => return Err("Ay sonunda gece yarısından sonrası belirsiz; örnek: `/zamanla her ayın 1'inde 00:00'da …`".into()),
        Ne::Ay(g) => Ne::Ay(g + 1),
        ne => ne,
    })
}

/// (kural, ilk tetik, saat söylenmediği için varsayılan mı alındı)
fn kur(z: &Zaman, simdi: u64, fark: Fark) -> Result<(Kural, u64, bool), String> {
    let s = simdi as i64;
    let bugun = yerel_gun(s, fark);
    if let Ne::Sonra(n) = z.ne {
        if n > 366 * 1440 {
            return Err("En çok bir yıl sonrası için iş kurulabilir.".into());
        }
        return Ok((Kural::Bir, simdi + n as u64 * 60, false));
    }
    if let Ne::Aralik(n, hizali) = z.ne {
        if n < EN_KISA_DK {
            return Err(format!("En sık {EN_KISA_DK} dakikada bir çalıştırılabilir."));
        }
        if n > EN_UZUN_DK {
            return Err("Aralık en çok 7 gün olabilir.".into());
        }
        let adim = n as i64 * 60;
        let ilk = if hizali { s + adim - (s + fark(s)).rem_euclid(adim) } else { s + adim };
        return Ok((Kural::Aralik { dk: n }, ilk as u64, false));
    }
    let tekrar = matches!(z.ne, Ne::Hafta(_) | Ne::Ay(_));
    let dk = match (z.dk, z.dilim) {
        (Some(d), _) => d,
        (None, _) if !tekrar => return Err("Saat kaçta? Örnek: `/zamanla yarın 9'da müziği aç`".into()),
        (None, None | Some(Dilim::Sabah)) => 9 * 60,
        (None, Some(Dilim::Ogle)) => 12 * 60,
        (None, Some(Dilim::OgledenSonra)) => 15 * 60,
        (None, Some(Dilim::Aksam)) => 19 * 60,
        (None, Some(Dilim::Gece)) => 23 * 60,
    };
    let bir = |ilk: i64| Ok((Kural::Bir, ilk as u64, false));
    let gece_yarisi = matches!(z.dilim, Some(Dilim::Gece | Dilim::Aksam)) && dk < 6 * 60;
    let ne = if gece_yarisi { geceyi_kaydir(z.ne)? } else { z.ne };
    let kural = match ne {
        Ne::Hafta(gunler) => Kural::Haftalik { gunler, dk },
        Ne::Ay(gun) => Kural::Aylik { gun, dk },
        // "yarın gece 12'de" yarının sonudur; "yarın gece 2'de" bu gece de olabilir.
        Ne::Gun(1) if gece_yarisi && dk >= 60 => {
            return Err("Gece yarısından sonrası için günü açık yaz; örnek: `/zamanla cumartesi 02:00'de …`".into())
        }
        Ne::Gun(n) => {
            let mut u = unix_yap(bugun + n, dk, fark);
            // "bu akşam 12'de": bugünün başı geçti, sonu kastediliyor.
            if gece_yarisi && (n == 1 || u <= s) {
                u = unix_yap(bugun + n + 1, dk, fark);
            }
            return if u > s { bir(u) } else { Err("O saat geçti; ileri bir saat yaz.".into()) };
        }
        Ne::HaftaGunu(g) => return bir(ileri(Kural::Haftalik { gunler: 1 << g, dk }, 0, simdi, fark) as i64),
        _ => return bir(ileri(Kural::Haftalik { gunler: 127, dk }, 0, simdi, fark) as i64),
    };
    Ok((kural, ileri(kural, 0, simdi, fark), z.dk.is_none()))
}

/// Metin kendisi zamanlanmış iş kuruyor mu? Çalıştırıcı da bununla denetleyebilir.
pub fn zamanlama_mi(metin: &str) -> bool {
    let v = ayir(metin);
    let t: Vec<&str> = v.iter().map(|s| s.sade.as_str()).collect();
    t.iter().any(|s| s.starts_with("/zamanla"))
        || (0..t.len()).any(|i| {
            zaman_coz(&t, i).is_some_and(|z| {
                let tekrar = matches!(z.ne, Ne::Hafta(_) | Ne::Ay(_));
                // "yarının programı", "her gün yaptığım liste" içerik olabilir; saatli olan zamanlamadır.
                z.ekli && (i == 0 || z.ne != Ne::Siradaki) || i == 0 && tekrar
            })
        })
}

fn komut_denetle(k: &str) -> Result<(), String> {
    if k.trim().is_empty() {
        return Err(format!("Ne yapılacağını da yaz. {ORNEK}"));
    }
    if k.chars().count() > EN_UZUN_KOMUT {
        return Err(format!("İş metni en çok {EN_UZUN_KOMUT} karakter olabilir."));
    }
    if zamanlama_mi(k) {
        return Err("Zamanlanmış iş yeni bir zamanlama kuramaz; tek bir zaman ve tek bir iş yaz.".into());
    }
    Ok(())
}

/// "25.00'da", "18.00-19.00"; "3.5" değil.
fn noktali_saat(s: &str) -> bool {
    s.split_once('.').is_some_and(|(a, b)| {
        let n = b.bytes().take_while(u8::is_ascii_digit).count();
        a.len() <= 2 && a.bytes().all(|c| c.is_ascii_digit()) && n == 2 && b[n..].starts_with(['\'', '-'])
    })
}

/// Baştaki zamanı ve kalan işi ayırır; iş metni aynen kalır.
fn ayristir(metin: &str) -> Result<(Zaman, &str), String> {
    let v = ayir(metin);
    let t: Vec<&str> = v.iter().map(|s| s.sade.as_str()).collect();
    let z = zaman_coz(&t, 0).ok_or_else(|| format!("Zamanı anlayamadım. {ORNEK}"))?;
    let komut = metin[v[z.son - 1].son..].trim();
    let kalan = &t[z.son..];
    let saatsiz = z.dk.is_none() && !matches!(z.ne, Ne::Aralik(..) | Ne::Sonra(_));
    if matches!(kalan.first(), Some(&"ve" | &"veya" | &"ile" | &"ya" | &"-"))
        || (0..kalan.len()).any(|i| saatsiz && saat_coz(kalan, i).is_some())
        // "18:00-19:00", "25:00": saat sanılıp anlaşılamayan sözcük işe karışmasın.
        || kalan.first().is_some_and(|k| k.starts_with(|c: char| c.is_ascii_digit()) && k.contains(':') || saatsiz && noktali_saat(k))
    {
        return Err(format!("Tek bir zaman yaz, saati günün hemen yanına koy. {ORNEK}"));
    }
    komut_denetle(komut)?;
    Ok((z, komut))
}

// ---------------------------------------------------------------------------
// Komut
// ---------------------------------------------------------------------------

fn saat_yaz(dk: i64) -> String {
    format!("{:02}:{:02}", dk / 60, dk % 60)
}

fn kural_yaz(k: Kural) -> String {
    match k {
        Kural::Bir => "bir kez".into(),
        Kural::Haftalik { gunler, dk } => {
            let g = match gunler {
                127 => "her gün".into(),
                31 => "hafta içi her gün".into(),
                96 => "hafta sonu".into(),
                m => {
                    let a: Vec<&str> = (0..7).filter(|i| m >> i & 1 == 1).map(|i| GUNLER[i].1).collect();
                    format!("her {}", a.join(", "))
                }
            };
            format!("{g} {}", saat_yaz(dk as i64))
        }
        Kural::Aylik { gun, dk } => {
            let g = if gun > 28 { format!("{gun}. günü (kısa ayda son gün)") } else { format!("{gun}. günü") };
            format!("her ayın {g} {}", saat_yaz(dk as i64))
        }
        Kural::Aralik { dk } if dk % 60 == 0 => format!("her {} saatte bir", dk / 60),
        Kural::Aralik { dk } => format!("her {dk} dakikada bir"),
    }
}

fn an_yaz(unix: u64, simdi: u64, fark: Fark) -> String {
    let u = unix as i64;
    let (gun, bugun) = (yerel_gun(u, fark), yerel_gun(simdi as i64, fark));
    let (_, a, g) = gunden_tarih(gun);
    let ad = match gun - bugun {
        0 => "bugün".into(),
        1 => "yarın".into(),
        _ => format!("{g} {} {}", AYLAR[a as usize - 1], GUNLER[hafta_gunu(gun)].1),
    };
    format!("{ad} {}", saat_yaz((u + fark(u)).rem_euclid(GUN) / 60))
}

/// `/zamanla`, `/zamanla <zaman> <iş>`, `/zamanla sil|durdur|baslat <no>`
pub fn komut_isle(arg: &str) -> String {
    match dosya_yolu() {
        Some(y) => komut_isle_yolla(&y, arg, simdi_unix(), &yerel_fark).unwrap_or_else(|e| e),
        None => "Ajan'ın veri klasörü bulunamadı.".into(),
    }
}

fn komut_isle_yolla(yol: &Path, arg: &str, simdi: u64, fark: Fark) -> Result<String, String> {
    let mut arg = arg.trim();
    if let Some((_, k)) = arg.split_once(char::is_whitespace).filter(|(a, _)| fold(a) == "/zamanla") {
        arg = k.trim();
    }
    let f = fold(arg);
    let p: Vec<&str> = f.split(' ').collect();
    if matches!(f.as_str(), "" | "/zamanla" | "liste" | "listele" | "goster") {
        return listele(yol, simdi, fark);
    }
    if matches!(p[0], "sil" | "iptal" | "durdur" | "baslat") && p.len() <= 2 {
        let no: u64 = p.get(1).and_then(|n| n.trim_matches(['#', '.']).parse().ok())
            .ok_or_else(|| format!("Numarasını da yaz: `/zamanla {} 1`. Numaralar için `/zamanla`.", p[0]))?;
        return degistir(yol, |v| {
            let k = v.iter().position(|i| i.id == no).ok_or_else(|| format!("{no} numaralı zamanlanmış iş yok."))?;
            match p[0] {
                "durdur" => {
                    v[k].durdu = true;
                    Ok(format!("Durduruldu: {}. Yeniden başlatmak için `/zamanla baslat {no}`.", v[k].komut))
                }
                "baslat" => {
                    let i = &mut v[k];
                    if i.kural == Kural::Bir && i.sonraki <= simdi {
                        return Err("Bu işin zamanı geçti; yeni bir zamanla yeniden kur.".into());
                    }
                    if i.durdu {
                        // Durmuşken geçen tetikler geriye dönük çalışmaz.
                        (i.durdu, i.kacti) = (false, false);
                        i.sonraki = ileri(i.kural, i.sonraki, simdi.max(i.son.unwrap_or(0).min(simdi + GUN as u64)), fark);
                    }
                    Ok(format!("Çalışıyor: {} (sıradaki: {})", i.komut, an_yaz(i.sonraki, simdi, fark)))
                }
                _ => Ok(format!("Silindi: {}", v.remove(k).komut)),
            }
        });
    }
    let (z, komut) = ayristir(arg)?;
    let (kural, sonraki, varsayilan) = kur(&z, simdi, fark)?;
    let id = degistir(yol, |v| {
        if v.len() >= EN_COK_IS {
            return Err(format!("En çok {EN_COK_IS} zamanlanmış iş olabilir; önce birini sil."));
        }
        if v.iter().any(|i| i.kural == kural && i.komut == komut && !i.durdu && (kural != Kural::Bir || i.sonraki == sonraki)) {
            return Err("Bu iş aynı zamanla zaten kurulu.".into());
        }
        let id = v
            .iter()
            .map(|i| i.id)
            .max()
            .and_then(|m| m.checked_add(1))
            .or_else(|| (1..=u64::MAX).find(|n| v.iter().all(|i| i.id != *n)))
            .ok_or("Yeni iş numarası üretilemedi.")?;
        v.push(Is { id, kural, komut: komut.into(), sonraki, son: None, durdu: false, kacti: false });
        Ok(id)
    })?;
    let ek = if varsayilan { "\nSaat söylemediğin için bu saati seçtim; değiştirmek için silip saatle yeniden yaz." } else { "" };
    Ok(format!(
        "Zamanlandı (**{id}**): {komut}\n{} · sıradaki: {}{ek}",
        kural_yaz(kural),
        an_yaz(sonraki, simdi, fark)
    ))
}

fn listele(yol: &Path, simdi: u64, fark: Fark) -> Result<String, String> {
    let mut v = yukle(yol)?;
    if v.is_empty() {
        return Ok(format!("Zamanlanmış iş yok. {ORNEK}"));
    }
    v.sort_by_key(|i| (i.durdu, i.sonraki, i.id));
    let mut s = String::from("**Zamanlanmış işler:**\n");
    for i in &v {
        let gecti = i.kural == Kural::Bir && i.sonraki <= simdi;
        let durum = match (i.durdu, i.kacti) {
            (true, true) => format!("kaçtı ({}), bilgisayar ya da Ajan kapalıydı", an_yaz(i.sonraki, simdi, fark)),
            (true, _) if gecti => format!("durduruldu, zamanı geçti ({})", an_yaz(i.sonraki, simdi, fark)),
            (true, _) => "durduruldu".into(),
            _ => format!("sıradaki: {}", an_yaz(i.sonraki, simdi, fark)),
        };
        s.push_str(&format!("- **{}** · {} · {} · {durum}\n", i.id, i.komut, kural_yaz(i.kural)));
    }
    s.push_str("Silmek için `/zamanla sil <no>`, durdurmak için `/zamanla durdur <no>`.");
    Ok(s)
}

// ---------------------------------------------------------------------------
// Doğal cümle
// ---------------------------------------------------------------------------

/// Emir kipi: "her gün 9'da işe gidiyorum" bir istek değildir.
const FIILLER: [&str; 34] = [
    "ac", "kapat", "duzenle", "toparla", "topla", "goster", "oku", "baslat", "durdur", "cal", "gonder", "yaz", "sil",
    "temizle", "yedekle", "kopyala", "tasi", "indir", "ozetle", "bosalt", "ara", "bul", "uyut", "kilitle", "listele",
    "olc", "yenile", "guncelle", "calistir", "al", "ekle", "soyle", "cevir", "getir",
];
/// Bunlarda zaman, yazılacak metnin parçası olabilir: "yarın 9'da geleceğimi ahmet'e yaz".
const ICERIKLI: [&str; 8] = ["yaz", "gonder", "ekle", "soyle", "cevir", "ara", "bul", "al"];

/// Net zamanlama cümlesini `/zamanla ...` komutuna çevirir. "... hatırlat" `/hatirlat`ındır.
pub fn cumle(metin: &str) -> Option<String> {
    let metin = metin.trim();
    if metin.starts_with('/') || metin.contains('\n') || metin.chars().count() > 300 {
        return None;
    }
    let v = ayir(metin);
    let t: Vec<&str> = v.iter().map(|s| s.sade.as_str()).collect();
    if matches!(
        t.join(" ").as_str(),
        "zamanlanmis isler" | "zamanlanmis islerim" | "zamanlanmis isleri goster" | "zamanlanmis islerimi goster"
            | "zamanlanmis isleri listele" | "zamanlanmis islerimi listele" | "zamanlanmis islerim neler"
    ) {
        return Some("/zamanla".into());
    }
    if let [no, "numarali", "zamanlanmis", "isi", f @ ("sil" | "durdur" | "baslat")] = t[..] {
        return no.parse::<u64>().ok().map(|n| format!("/zamanla {f} {n}"));
    }
    if t.iter().any(|s| s.starts_with("hatirlat")) {
        return None;
    }
    let bas = t.iter().take_while(|s| matches!(**s, "ajan" | "lutfen" | "hey" | "hadi" | "haydi")).count();
    // Zaman ortadaysa ("indirilenleri her cuma 18:00'de düzenle") yalnız "her ..." kabul edilir.
    let i = if zaman_coz(&t, bas).is_some() { bas } else { (bas + 1..t.len().min(bas + 7)).find(|i| t[*i] == "her")? };
    let z = zaman_coz(&t, i)?;
    // "bir de youtube'u aç" saat bir degildir.
    let zs = &t[i..z.son];
    if matches!(zs, ["birde"] | [.., "bir", "de"]) && !zs.contains(&"saat") && z.dilim.is_none() {
        return None;
    }
    // "hafta içi sunumunu aç": yineleme "her" ya da saatle söylenir.
    if zs[0].starts_with("hafta") && z.ne == Ne::Hafta(31) && z.dk.is_none() && !zs.contains(&"her") {
        return None;
    }
    let mut son = t.len();
    while son > 0 && t[son - 1] == "lutfen" {
        son -= 1;
    }
    let kibar = son > 1 && matches!(t[son - 1], "misin" | "musun");
    let fiil = *t.get(son.checked_sub(1 + kibar as usize)?).filter(|_| son - kibar as usize > z.son)?;
    let uyar = |f: &&&str| if kibar { fiil.strip_prefix(**f).is_some_and(|e| matches!(e, "r" | "ar" | "er" | "ir" | "ur")) } else { fiil == **f };
    // "çalar mısın": "cal" + "ar"
    let fiil = FIILLER.iter().find(uyar)?;
    let tek = !matches!(z.ne, Ne::Hafta(_) | Ne::Ay(_) | Ne::Aralik(..));
    if (tek || i > bas) && ICERIKLI.contains(fiil) {
        return None;
    }
    // Yalın "18:00 ..." ya da saatsiz tek seferlik gün belirsizdir.
    if tek && !z.ekli {
        return None;
    }
    // "her gün 9'da başlayan dersi aç": zaman işin değil, nesnenin.
    let ilk = t[z.son];
    if ["yan", "yen", "lan", "len", "gan", "ten", "tan", "ki"].iter().any(|e| ilk.ends_with(e)) || matches!(ilk, "olan" | "degil")
        || ["digi", "dugu", "tigi", "tugu", "ecegi", "acagi"].iter().any(|e| ilk.contains(e))
    {
        return None;
    }
    let zaman = &metin[v[i].bas..v[z.son - 1].son];
    let once = metin[v[bas].bas..v[i].bas].trim();
    let sonra = metin[v[z.son - 1].son..].trim();
    let komut = format!("{zaman} {}", if once.is_empty() { sonra.into() } else { format!("{once} {sonra}") });
    ayristir(&komut).is_ok().then(|| format!("/zamanla {komut}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    const UTC3: i64 = 3 * 3600;
    fn tr(_: i64) -> i64 {
        UTC3
    }
    /// Orta Avrupa 2026: 29 Mart 01:00 UTC'de +2, 25 Ekim 01:00 UTC'de +1.
    fn avrupa(u: i64) -> i64 {
        let (b, s) = (gun_no((2026, 3, 29)) * GUN + 3600, gun_no((2026, 10, 25)) * GUN + 3600);
        if (b..s).contains(&u) { 7200 } else { 3600 }
    }
    fn an(t: (i32, u32, u32), sa: u32, dk: u32) -> u64 {
        (gun_no(t) * GUN + (sa * 3600 + dk * 60) as i64 - UTC3) as u64
    }
    /// 22 Aralık 2026 Salı 10:00
    fn simdi() -> u64 {
        an((2026, 12, 22), 10, 0)
    }
    struct Gecici(PathBuf);
    impl Drop for Gecici {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn gecici() -> (Gecici, PathBuf) {
        static N: AtomicUsize = AtomicUsize::new(0);
        let d = std::env::temp_dir().join(format!("ajan-zamanla-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        let y = d.join("zamanlanmis.json");
        (Gecici(d), y)
    }
    fn coz(m: &str) -> Result<(Kural, u64, String), String> {
        let (z, k) = ayristir(m)?;
        kur(&z, simdi(), &tr).map(|(a, b, _)| (a, b, k.to_string()))
    }
    fn is(kural: Kural, sonraki: u64) -> Is {
        Is { id: 1, kural, komut: "müziği aç".into(), sonraki, son: None, durdu: false, kacti: false }
    }

    #[test]
    fn zamanlar_cozulur() {
        use Kural::*;
        let h = |gunler, dk| Haftalik { gunler, dk };
        for (m, kural, ilk) in [
            ("her cuma 18:00'de X", h(16, 1080), an((2026, 12, 25), 18, 0)),
            ("her sabah 9'da X", h(127, 540), an((2026, 12, 23), 9, 0)),
            ("hafta içi her gün 8:30'da X", h(31, 510), an((2026, 12, 23), 8, 30)),
            ("Hafta sonları 11.15’te X", h(96, 675), an((2026, 12, 26), 11, 15)),
            ("her gün X", h(127, 540), an((2026, 12, 23), 9, 0)),
            ("her gün saat 12 X", h(127, 720), an((2026, 12, 22), 12, 0)),
            ("her akşam 8'de X", h(127, 1200), an((2026, 12, 22), 20, 0)),
            ("her gece 12'de X", h(127, 0), an((2026, 12, 23), 0, 0)),
            ("her pazartesi, çarşamba ve cuma günü dokuz buçukta X", h(21, 570), an((2026, 12, 23), 9, 30)),
            ("cumaları on birde X", h(16, 660), an((2026, 12, 25), 11, 0)),
            ("her ayın 1'inde X", Aylik { gun: 1, dk: 540 }, an((2027, 1, 1), 9, 0)),
            ("her ayın 31'inde 10:00'da X", Aylik { gun: 31, dk: 600 }, an((2026, 12, 31), 10, 0)),
            ("her ayın son günü 10'da X", Aylik { gun: 31, dk: 600 }, an((2026, 12, 31), 10, 0)),
            ("her 2 saatte bir X", Aralik { dk: 120 }, an((2026, 12, 22), 12, 0)),
            ("yarım saatte bir X", Aralik { dk: 30 }, an((2026, 12, 22), 10, 30)),
            ("her saat başı X", Aralik { dk: 60 }, an((2026, 12, 22), 11, 0)),
            ("yarın 9'da X", Bir, an((2026, 12, 23), 9, 0)),
            ("yarın akşam 8 de X", Bir, an((2026, 12, 23), 20, 0)),
            ("bu akşam 8'de X", Bir, an((2026, 12, 22), 20, 0)),
            ("bu gece 2'de X", Bir, an((2026, 12, 23), 2, 0)),
            ("cuma günü 18:00'de X", Bir, an((2026, 12, 25), 18, 0)),
            ("09:00 X", Bir, an((2026, 12, 23), 9, 0)),
            ("20 dakika sonra X", Bir, an((2026, 12, 22), 10, 20)),
        ] {
            assert_eq!(coz(m), Ok((kural, ilk, "X".into())), "{m}");
        }
    }

    #[test]
    fn adli_gunun_gecesi_ertesi_gune_baglanir() {
        use Kural::*;
        let h = |gunler, dk| Haftalik { gunler, dk };
        for (m, kural, ilk) in [
            ("her cuma gece 12'de X", h(32, 0), an((2026, 12, 26), 0, 0)),
            ("cuma gece 12'de X", Bir, an((2026, 12, 26), 0, 0)),
            ("cuma günü gece 2'de X", Bir, an((2026, 12, 26), 2, 0)),
            ("her cuma akşam 12:30'da X", h(32, 30), an((2026, 12, 26), 0, 30)),
            ("her pazar gece 12'de X", h(1, 0), an((2026, 12, 28), 0, 0)),
            ("pazar gece 1'de X", Bir, an((2026, 12, 28), 1, 0)),
            ("hafta içi gece 12'de X", h(62, 0), an((2026, 12, 23), 0, 0)),
            ("her ayın 5'inde gece 12'de X", Aylik { gun: 6, dk: 0 }, an((2027, 1, 6), 0, 0)),
            ("her ayın son günü gece 12'de X", Aylik { gun: 1, dk: 0 }, an((2027, 1, 1), 0, 0)),
            ("bu akşam 12'de X", Bir, an((2026, 12, 23), 0, 0)),
            ("bugün gece 2'de X", Bir, an((2026, 12, 23), 2, 0)),
            ("yarın gece 12'de X", Bir, an((2026, 12, 24), 0, 0)),
            // Gün adı yoksa ya da saat gece yarısından önceyse kayma yok.
            ("her gece 12'de X", h(127, 0), an((2026, 12, 23), 0, 0)),
            ("her akşam 12'de X", h(127, 0), an((2026, 12, 23), 0, 0)),
            ("bu gece 12'de X", Bir, an((2026, 12, 23), 0, 0)),
            ("gece 12'de X", Bir, an((2026, 12, 23), 0, 0)),
            ("her cuma gece 11'de X", h(16, 1380), an((2026, 12, 25), 23, 0)),
            ("her cuma 00:00'da X", h(16, 0), an((2026, 12, 25), 0, 0)),
            ("her cuma öğle 12'de X", h(16, 720), an((2026, 12, 25), 12, 0)),
        ] {
            assert_eq!(coz(m), Ok((kural, ilk, "X".into())), "{m}");
        }
        assert!(coz("her ayın 30'unda gece 12'de X").is_err() && coz("yarın gece 2'de X").is_err());
        // Gece yarısını geçmişken: "bugün gece 2'de" birazdan, "cuma gece 2'de" de cumartesi 00:30'da öyle.
        let kur_an = |m: &str, s| kur(&ayristir(m).unwrap().0, s, &tr).unwrap().1;
        assert_eq!(kur_an("bugün gece 2'de X", an((2026, 12, 22), 0, 30)), an((2026, 12, 22), 2, 0));
        assert_eq!(kur_an("cuma gece 2'de X", an((2026, 12, 26), 0, 30)), an((2026, 12, 26), 2, 0));
    }

    #[test]
    fn elle_durdurulan_kacti_diye_gorunmez() {
        let (_g, y) = gecici();
        let s = simdi();
        // `kacti` alanı olmayan eski dosya.
        crate::dosya::atomik_yaz(&y, format!(r#"[{{"id":1,"kural":{{"tur":"bir"}},"komut":"eski","sonraki":{},"son":null,"durdu":true}}]"#, s - 60)).unwrap();
        for m in ["20 dakika sonra durdurulan", "20 dakika sonra kaçan"] {
            komut_isle_yolla(&y, m, s, &tr).unwrap();
        }
        komut_isle_yolla(&y, "durdur 2", s, &tr).unwrap();
        let sonra = s + 6 * 3600;
        assert!(tetikleri_al(&y, sonra, &tr).is_empty());
        let l = listele(&y, sonra, &tr).unwrap();
        let satir = |a: &str| l.lines().find(|x| x.contains(a)).unwrap().to_string();
        assert!(satir("eski").contains("durduruldu, zamanı geçti") && satir("durdurulan").contains("durduruldu, zamanı geçti"), "{l}");
        assert!(satir("kaçan").contains("kaçtı (bugün 10:20)"), "{l}");
        assert!(listele(&y, s, &tr).unwrap().contains("durdurulan · bir kez · durduruldu\n"));
    }

    #[test]
    fn is_metni_aynen_kalir() {
        assert_eq!(coz("her gün 9'da  Şu  siteleri aç: a.com, b.com!").unwrap().2, "Şu  siteleri aç: a.com, b.com!");
        // Yalın sayı saat değil, işin parçası.
        assert_eq!(coz("her gün 3 site aç").unwrap().2, "3 site aç");
    }

    #[test]
    fn belirsiz_ve_yasak_zamanlar_reddedilir() {
        for m in [
            "", "müziği aç", "her", "her gün", "her cuma 18:00'de", "her 4 dakikada bir X", "her 0 dakikada bir X", "her 999999999 saatte bir X",
            "bugün 9'da X", "yarın X", "yarın gece 2'de X", "her gün 25:00'de X", "her gün 18:00-19:00 X", "her gün 9'da ve 18'de X",
            "her gün indirilenleri 18:00'de düzenle", "her ayın 32'sinde X", "her gün 9'da 18:00'de X",
            "her gün 9'da /zamanla her gün 10'da X", "her gün 9'da her cuma 10'da müziği aç", "her gün 9'da 10 dakika sonra müziği kapat",
            "her gün 9'da müziği aç sonra her 5 dakikada bir sesi aç", "9999999 saat sonra X",
            "her gün 25.00'da X", "her gün 18.00-19.00 X",
        ] {
            assert!(coz(m).is_err(), "{m}: {:?}", coz(m));
        }
        assert!(coz(&format!("her gün 9'da {}", "a".repeat(501))).is_err());
        assert!(!zamanlama_mi("yarının programını aç") && !zamanlama_mi("/hatirlat 10 dk mola") && !zamanlama_mi("18:00 dersini aç"));
    }

    #[test]
    fn ay_sonu_kisa_ayda_son_gune_gelir() {
        let k = Kural::Aylik { gun: 31, dk: 600 };
        let mut t = an((2027, 12, 31), 10, 0);
        for g in [(2028, 1, 31), (2028, 2, 29), (2028, 3, 31), (2028, 4, 30)] {
            t = ileri(k, t, t, &tr);
            assert_eq!(t, an(g, 10, 0), "{g:?}");
        }
    }

    #[test]
    fn yaz_saatinde_yerel_saat_korunur() {
        let yerel = |u: u64| ((u as i64 + avrupa(u as i64)).rem_euclid(GUN) / 60) as u32;
        // 02:30 atlanan saat (29 Mart) ve iki kez yaşanan saat (25 Ekim): günde tam bir tetik.
        for (bas, dk, beklenen) in [
            ((2026, 3, 27), 540, vec![540; 4]),
            ((2026, 3, 27), 150, vec![150, 210, 150, 150]),
            ((2026, 10, 23), 150, vec![150; 4]),
        ] {
            let k = Kural::Haftalik { gunler: 127, dk };
            let mut t = (gun_no(bas) * GUN + 12 * 3600) as u64;
            let mut gunler = Vec::new();
            let mut saatler = Vec::new();
            for _ in 0..4 {
                t = ileri(k, t, t, &avrupa);
                gunler.push(yerel_gun(t as i64, &avrupa));
                saatler.push(yerel(t));
            }
            assert_eq!(saatler, beklenen);
            assert!(gunler.windows(2).all(|g| g[1] == g[0] + 1), "{gunler:?}");
        }
    }

    #[test]
    fn kacan_is_en_cok_bir_kez_ve_tazeyse_calisir() {
        let k = Kural::Haftalik { gunler: 127, dk: 540 };
        let t = an((2026, 12, 20), 9, 0);
        // 1 saat 59 dk gecikme: bir kez.
        let mut v = vec![is(k, t)];
        let (_, c) = guncelle(&mut v, t + 7140, &tr);
        assert_eq!(c.len(), 1);
        assert_eq!(v[0].sonraki, t + 86_400);
        assert!(guncelle(&mut v, t + 7142, &tr).1.is_empty());
        // İki gün kapalı: çalışmaz, sıradaki zamana geçer.
        let mut v = vec![is(k, t)];
        assert_eq!(guncelle(&mut v, t + 2 * 86_400 + 7201, &tr), (true, vec![]));
        assert_eq!(v[0].sonraki, t + 3 * 86_400);
        // 30 dakikalık iş 5 saat kaçtı: ritmi korunur, birikenler çalışmaz.
        let mut v = vec![is(Kural::Aralik { dk: 30 }, t)];
        assert!(guncelle(&mut v, t + 5 * 3600 + 60, &tr).1.is_empty());
        assert_eq!(v[0].sonraki, t + 5 * 3600 + 1800);
        // Tek seferlik: tazeyse çalışıp silinir, eskiyse "kaçtı" diye bir hafta görünür.
        let mut v = vec![is(Kural::Bir, t)];
        assert_eq!((guncelle(&mut v, t + 5, &tr).1.len(), v.len()), (1, 0));
        let mut v = vec![is(Kural::Bir, t)];
        assert_eq!((guncelle(&mut v, t + 8000, &tr).1.len(), v[0].durdu), (0, true));
        guncelle(&mut v, t + 8 * 86_400, &tr);
        assert!(v.is_empty());
    }

    #[test]
    fn saat_degisince_tetik_yinelenmez_ve_kaybolmaz() {
        let k = Kural::Haftalik { gunler: 127, dk: 540 };
        let t = an((2026, 12, 22), 9, 0);
        let mut v = vec![is(k, t)];
        assert_eq!(guncelle(&mut v, t + 1, &tr).1.len(), 1);
        // Saat bir saat geri alındı: 09:00 yeniden gelir ama iş ikinci kez çalışmaz.
        assert!(guncelle(&mut v, t - 3600, &tr).1.is_empty());
        assert!(guncelle(&mut v, t + 2, &tr).1.is_empty());
        assert_eq!(v[0].sonraki, t + 86_400);
        // Saat yanlışlıkla 2030 iken iş çalıştı, sonra düzeldi: iş 2030'u beklemez.
        let yanlis = an((2030, 1, 1), 9, 0);
        v[0].sonraki = yanlis;
        assert_eq!(guncelle(&mut v, yanlis + 1, &tr).1.len(), 1);
        guncelle(&mut v, t + 100, &tr);
        assert_eq!(v[0].sonraki, t + 86_400);
        let mut v = vec![is(Kural::Aralik { dk: 30 }, yanlis)];
        guncelle(&mut v, t, &tr);
        assert_eq!(v[0].sonraki, t + 1800);
        // Aralıklı iş çalıştıktan sonra saat bir gün geri alındı: bir gün beklemez.
        let mut v = vec![is(Kural::Aralik { dk: 30 }, t + 86_400)];
        assert_eq!(guncelle(&mut v, t + 86_401, &tr).1.len(), 1);
        guncelle(&mut v, t, &tr);
        assert_eq!(v[0].sonraki, t + 1800);
        // Saat dilimi değişti: 09:00 yeni yerel saatle.
        let mut v = vec![is(k, t + 86_400)];
        guncelle(&mut v, t + 60, &|_| 0);
        assert_eq!(v[0].sonraki, t + UTC3 as u64);
    }

    #[test]
    fn iki_surec_ayni_tetigi_alamaz() {
        let (_g, y) = gecici();
        let t = simdi();
        let liste: Vec<Is> = (1..=5).map(|id| Is { id, ..is(Kural::Aralik { dk: 30 }, t) }).collect();
        kaydet(&y, &liste).unwrap();
        let n = AtomicUsize::new(0);
        std::thread::scope(|s| {
            for _ in 0..8 {
                s.spawn(|| n.fetch_add(tetikleri_al(&y, t + 1, &tr).len(), Ordering::SeqCst));
            }
        });
        assert_eq!(n.into_inner(), 5);
    }

    #[test]
    #[cfg(windows)]
    fn kaydedilemeyen_tetik_calismaz_sonra_bir_kez_calisir() {
        use std::os::windows::fs::OpenOptionsExt;
        let (_g, y) = gecici();
        let t = simdi();
        kaydet(&y, &[is(Kural::Aralik { dk: 30 }, t)]).unwrap();
        let tutan = std::fs::OpenOptions::new().read(true).share_mode(1).open(&y).unwrap();
        assert!(tetikleri_al(&y, t + 1, &tr).is_empty());
        drop(tutan);
        assert_eq!(tetikleri_al(&y, t + 4, &tr).len(), 1);
        assert!(tetikleri_al(&y, t + 6, &tr).is_empty());
    }

    #[test]
    fn bozuk_dosya_saklanir_ve_yeni_is_kurulur() {
        let (_g, y) = gecici();
        crate::dosya::atomik_yaz(&y, "[{\"id\": 1,").unwrap();
        assert!(tetikleri_al(&y, simdi(), &tr).is_empty());
        assert!(y.with_file_name("zamanlanmis.json.bozuk").exists());
        assert_eq!(std::fs::read_to_string(&y).unwrap(), "[]");
        komut_isle_yolla(&y, "her gün 11'de müziği aç", simdi(), &tr).unwrap();
        // Elle bozulan kayıt ötekileri götürmez, 1 saniyelik döngü kuramaz.
        let mut v = yukle(&y).unwrap();
        v.push(Is { id: 9, ..is(Kural::Aralik { dk: 0 }, 0) });
        v.push(Is { id: 8, komut: "her gün 9'da x aç".into(), ..is(Kural::Bir, simdi()) });
        kaydet(&y, &v).unwrap();
        assert!(tetikleri_al(&y, simdi(), &tr).is_empty());
        assert_eq!(yukle(&y).unwrap().len(), 1);
    }

    #[test]
    fn komutlar() {
        let (_g, y) = gecici();
        let s = simdi();
        let k = |a: &str, simdi| komut_isle_yolla(&y, a, simdi, &tr).unwrap_or_else(|e| e);
        assert!(k("", s).contains("Zamanlanmış iş yok"));
        let m = k("/zamanla her cuma 18:00'de İndirilenleri düzenle", s);
        assert!(m.contains("**1**") && m.contains("İndirilenleri düzenle") && m.contains("her Cuma 18:00 · sıradaki: 25 Aralık Cuma 18:00"), "{m}");
        assert!(k("her cuma 18:00'de İndirilenleri düzenle", s).contains("zaten kurulu"));
        assert!(k("her gün siteleri aç", s).contains("Saat söylemediğin"));
        assert!(k("yarın 9'da müziği aç", s).contains("bir kez · sıradaki: yarın 09:00"));
        assert!(k("durdur 2", s).starts_with("Durduruldu"));
        let l = k("liste", s);
        assert!(l.contains("**2** · siteleri aç · her gün 09:00 · durduruldu") && l.find("**3**") < l.find("**1**"), "{l}");
        // Durmuşken geçen tetik başlatınca geriye dönük çalışmaz.
        assert!(tetikleri_al(&y, s + 86_400, &tr).iter().all(|i| i.id == 3));
        assert!(k("başlat 2", s + 86_400).contains("sıradaki: yarın 09:00"));
        assert!(tetikleri_al(&y, s + 86_401, &tr).is_empty());
        assert!(k("sil 1", s).starts_with("Silindi") && k("sil 1", s).contains("yok") && k("sil", s).contains("Numarasını"));
        for i in 0..EN_COK_IS {
            k(&format!("her gün 10'da iş {i}"), s);
        }
        assert_eq!(yukle(&y).unwrap().len(), EN_COK_IS);
        assert!(k("her gün 10'da bir iş daha", s).contains("En çok 50"));
    }

    #[test]
    fn arka_plan_isi_bir_kez_verir_ve_gorevli_degilse_dokunmaz() {
        let (_g, y) = gecici();
        kaydet(&y, &[is(Kural::Aralik { dk: 5 }, simdi_unix())]).unwrap();
        let alinan = Arc::new(Mutex::new(Vec::new()));
        let a = alinan.clone();
        let ver: Arc<dyn Fn(&Is) + Send + Sync> = Arc::new(move |i| {
            a.lock().unwrap().push(i.komut.clone());
            panic!("çalıştırıcı çöktü");
        });
        let _pasif = Zamanlayici::baslat_kosulla(y.clone(), ver.clone(), || false);
        std::thread::sleep(Duration::from_millis(300));
        assert!(alinan.lock().unwrap().is_empty());
        let _z = Zamanlayici::baslat_kosulla(y, ver, || true);
        std::thread::sleep(Duration::from_millis(2600));
        assert_eq!(*alinan.lock().unwrap(), ["müziği aç"]);
    }

    #[test]
    fn isletim_sisteminin_saati_akla_yatkin() {
        let f = yerel_fark(simdi_unix() as i64);
        assert!(f.abs() <= 14 * 3600 && f % 900 == 0, "{f}");
    }

    #[test]
    fn net_cumleler_komuta_cevrilir() {
        for (m, k) in [
            ("her cuma 18:00'de indirilenleri düzenle", "/zamanla her cuma 18:00'de indirilenleri düzenle"),
            ("Her sabah 9'da a.com ve b.com sitelerini aç.", "/zamanla Her sabah 9'da a.com ve b.com sitelerini aç."),
            ("indirilenleri her cuma 18:00'de düzenle", "/zamanla her cuma 18:00'de indirilenleri düzenle"),
            ("Ajan, hafta içi her gün 8:30'da müzik çalar mısın?", "/zamanla hafta içi her gün 8:30'da müzik çalar mısın?"),
            ("her ayın 1'inde geri dönüşüm kutusunu boşalt", "/zamanla her ayın 1'inde geri dönüşüm kutusunu boşalt"),
            ("her 2 saatte bir ekran görüntüsü al", "/zamanla her 2 saatte bir ekran görüntüsü al"),
            ("yarın 9'da spotify'ı aç", "/zamanla yarın 9'da spotify'ı aç"),
            ("her gün chrome'u aç", "/zamanla her gün chrome'u aç"),
            ("hafta içi 9'da chrome'u aç", "/zamanla hafta içi 9'da chrome'u aç"),
            ("hafta içi her gün chrome'u aç", "/zamanla hafta içi her gün chrome'u aç"),
            ("yarın saat birde chrome'u aç", "/zamanla yarın saat birde chrome'u aç"),
            ("her gün 9'da notu ahmet'e gönder", "/zamanla her gün 9'da notu ahmet'e gönder"),
            ("zamanlanmış işlerimi göster", "/zamanla"),
            ("3 numaralı zamanlanmış işi sil", "/zamanla sil 3"),
        ] {
            assert_eq!(cumle(m).as_deref(), Some(k), "{m}");
        }
    }

    #[test]
    fn baska_cumleler_yakalanmaz() {
        for m in [
            "her gün 9'da ilacımı hatırlat", "yarın 9'da dersi hatırlat", "her cuma 18:00'de toplantım var", "her gün 9'da işe gidiyorum",
            "yarın 9'da sınavım var", "yarın 9'da geleceğimi ahmet'e yaz", "ahmet'e her gün 9'da geldiğimi yaz", "yarın chrome'u aç",
            "her gün 9'da başlayan dersi aç", "her gün indirilenleri 18:00'de düzenle", "her şeyi kapat", "her pencereyi kapat", "her iki dosyayı aç",
            "müziği aç", "saat kaç", "bugün ne var", "cuma günü ne yapacağım", "18:00 dersini aç", "her gün 9'da ve 18'de müzik çal",
            "hafta içi sunumunu aç", "haftaiçi raporunu göster", "birde youtube'u aç", "yarın bir de chrome'u aç",
            "her gün 9'da geleceğimi ahmet'e yaz", "her gün 9'da çektiğim videoyu aç", "her gün 9'da değil 10'da spotify'ı aç",
            "not al: her gün 9'da ilaç", "her gün 9'da", "pazar listesini aç", "yarım saat sonra çayı hatırlat", "/zamanla x", "",
        ] {
            assert_eq!(cumle(m), None, "{m}");
        }
    }

    #[test]
    fn u64_max_id_tasmaz() {
        let (_g, y) = gecici();
        let mut eski = is(Kural::Aralik { dk: 60 }, simdi_unix() + 3600);
        eski.id = u64::MAX;
        kaydet(&y, &[eski]).unwrap();
        let sonuc = komut_isle_yolla(&y, "her gün 10'da yeni iş", simdi(), &tr).unwrap();
        assert!(sonuc.contains("(**1**)"), "{sonuc}");
        let liste = yukle(&y).unwrap();
        assert_eq!(liste.len(), 2);
        assert!(liste.iter().any(|i| i.id == 1));
    }
}
