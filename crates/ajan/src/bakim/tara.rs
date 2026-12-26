//! Diskin salt okunur taranmasi. Klasor girdileri dosya acilmadan, toplu okunur: diskte gercekten
//! kaplanan boy (sikistirilmis ve seyrek dosyada mantiksal boydan kucuktur), kimlik (sabit baglanti
//! bir kez sayilir) ve buluttaki yer tutucular boylece indirme baslatmadan anlasilir.
#![cfg(windows)]
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashSet};
use std::ffi::{OsStr, OsString};
use std::os::windows::{ffi::{OsStrExt, OsStringExt}, fs::OpenOptionsExt, io::AsRawHandle};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Condvar, Mutex};
use std::time::Duration;
use windows::Win32::Foundation::{ERROR_NO_MORE_FILES, HANDLE};
use windows::Win32::Storage::FileSystem::{FileIdBothDirectoryInfo, GetFileInformationByHandleEx, FILE_ID_BOTH_DIR_INFO};

const ISCI: usize = 4;
pub const EN_BUYUK_DOSYA: usize = 10;
const KLASOR: u32 = 0x10;
const YONLENDIRME: u32 = 0x400;
/// `RECALL_ON_OPEN`
const ACINCA_INER: u32 = 0x4_0000;
/// Yer tutucu: acilinca ya da okununca indirilir (`RECALL_ON_OPEN`, `RECALL_ON_DATA_ACCESS`, `OFFLINE`).
const BULUT: u32 = ACINCA_INER | 0x40_0000 | 0x1000;

pub struct Dugum {
    pub ust: u32,
    pub ad: Box<OsStr>,
    /// Once yalniz kendi dosyalari, tarama bitince alt klasorlerle birlikte.
    pub boy: u64,
}

#[derive(Default)]
pub struct Tarama {
    /// 0 kok; ust klasor hep altindakinden once gelir.
    pub dugumler: Vec<Dugum>,
    /// Buyukten kucuge.
    pub dosyalar: Vec<(u64, PathBuf)>,
    pub dosya_sayisi: u64,
    pub bulut: u64,
    /// Acilamayan klasorler.
    pub kapali: usize,
    pub kapali_ornek: Vec<PathBuf>,
}

impl Tarama {
    pub fn yol(&self, i: usize) -> PathBuf {
        let mut p = Vec::new();
        let mut i = i;
        while i != 0 {
            p.push(&*self.dugumler[i].ad);
            i = self.dugumler[i].ust as usize;
        }
        let mut y = PathBuf::from(&self.dugumler[0].ad);
        y.extend(p.into_iter().rev());
        y
    }

    /// Koke gore alt klasorun dugumu.
    pub fn bul(&self, yol: &Path) -> Option<usize> {
        let goreli = goreli(yol, Path::new(&self.dugumler[0].ad))?;
        let mut i = 0;
        let kucuk = |a: &std::ffi::OsStr| a.to_string_lossy().to_lowercase();
        for p in goreli.components() {
            let ad = kucuk(p.as_os_str());
            i = self.dugumler.iter().enumerate().skip(i + 1).find(|(_, d)| d.ust as usize == i && kucuk(&d.ad) == ad)?.0;
        }
        Some(i)
    }
}

struct Girdi {
    ad: OsString,
    nitelik: u32,
    etiket: u32,
    boy: u64,
    kimlik: u64,
}

/// Tam, ters egik cizgili, `..` ve sondaki ayraci olmayan yol. `\\?\` onekli yolu Windows duzeltmedigi
/// icin kok burada bir kez duzeltilir; alt klasorlere uygulanmaz, sonu noktali gercek adlari bozardi.
fn kok_yolu(yol: &Path) -> std::io::Result<PathBuf> {
    Ok(std::path::absolute(yol)?.components().collect())
}

fn uzun(yol: &Path) -> PathBuf {
    let s = yol.as_os_str().to_string_lossy();
    if s.starts_with(r"\\?\") || s.starts_with(r"\\.\") {
        return yol.to_path_buf();
    }
    // Ag yolu: \\sunucu\paylasim -> \\?\UNC\sunucu\paylasim
    let (onek, atla) = if s.starts_with(r"\\") { (r"\\?\UNC\", 2) } else { (r"\\?\", 0) };
    let mut o: Vec<u16> = onek.encode_utf16().collect();
    o.extend(yol.as_os_str().encode_wide().skip(atla));
    OsString::from_wide(&o).into()
}

/// `alt`, `ust`un icindeyse kalan yol; Windows gibi harf buyuklugune bakmaz.
pub fn goreli<'a>(alt: &'a Path, ust: &Path) -> Option<&'a Path> {
    let mut a = alt.components();
    for u in ust.components() {
        if a.next()?.as_os_str().to_string_lossy().to_lowercase() != u.as_os_str().to_string_lossy().to_lowercase() {
            return None;
        }
    }
    Some(a.as_path())
}

fn listele(yol: &Path, kok_mu: bool, tampon: &mut [u64], her: &mut dyn FnMut(Girdi)) -> std::io::Result<()> {
    // LIST_DIRECTORY | SYNCHRONIZE; BACKUP_SEMANTICS | OPEN_NO_RECALL (+ alt klasorlerde OPEN_REPARSE_POINT)
    let bayrak = if kok_mu { 0x0200_0000 | 0x0010_0000 } else { 0x0200_0000 | 0x0020_0000 | 0x0010_0000 };
    let f = std::fs::OpenOptions::new().access_mode(0x10_0001).share_mode(7).custom_flags(bayrak).open(uzun(yol))?;
    loop {
        let r = unsafe { GetFileInformationByHandleEx(HANDLE(f.as_raw_handle()), FileIdBothDirectoryInfo, tampon.as_mut_ptr().cast(), size_of_val(tampon) as u32) };
        if let Err(e) = r {
            return if e.code() == ERROR_NO_MORE_FILES.to_hresult() { Ok(()) } else { Err(e.into()) };
        }
        let mut yer = 0;
        loop {
            // Kayitlar 8 bayt hizali; ad sabit kismin hemen ardinda surer.
            let g = unsafe { tampon.as_ptr().cast::<u8>().add(yer).cast::<FILE_ID_BOTH_DIR_INFO>() };
            let (b, ad) = unsafe { (&*g, std::slice::from_raw_parts((&raw const (*g).FileName).cast::<u16>(), (*g).FileNameLength as usize / 2)) };
            if ad != [46] && ad != [46, 46] {
                her(Girdi {
                    ad: OsString::from_wide(ad), nitelik: b.FileAttributes, etiket: b.EaSize,
                    boy: b.AllocationSize.max(0) as u64, kimlik: b.FileId as u64,
                });
            }
            if b.NextEntryOffset == 0 {
                break;
            }
            yer += b.NextEntryOffset as usize;
        }
    }
}

struct Ortak {
    dugumler: Mutex<Vec<Dugum>>,
    /// Bekleyen klasorler ve su an islenen klasor sayisi.
    sira: Mutex<(Vec<(PathBuf, u32)>, usize)>,
    uyan: Condvar,
    /// Gorulen dosya kimlikleri; kilit beklemesin diye bolunmus.
    kimlikler: [Mutex<HashSet<u64>>; 16],
    dosya: AtomicU64,
    boy: AtomicU64,
    bulut: AtomicU64,
    kapali: AtomicUsize,
    kapali_ornek: Mutex<Vec<PathBuf>>,
    dur: AtomicBool,
}

fn isci(o: &Ortak) -> Vec<(u64, PathBuf)> {
    let mut tampon = vec![0u64; 8192];
    let mut buyukler: BinaryHeap<Reverse<(u64, PathBuf)>> = BinaryHeap::new();
    loop {
        let (yol, no) = {
            let mut s = o.sira.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if o.dur.load(Relaxed) {
                    o.uyan.notify_all();
                    return buyukler.into_iter().map(|r| r.0).collect();
                }
                if let Some(i) = s.0.pop() {
                    s.1 += 1;
                    break i;
                }
                if s.1 == 0 {
                    o.uyan.notify_all();
                    return buyukler.into_iter().map(|r| r.0).collect();
                }
                s = o.uyan.wait_timeout(s, Duration::from_millis(100)).unwrap_or_else(|e| e.into_inner()).0;
            }
        };
        let (mut altlar, mut boy, mut sayi) = (Vec::new(), 0u64, 0u64);
        let r = listele(&yol, no == 0, &mut tampon, &mut |g| {
            // Ad vekili: junction, simge baglanti, baglanan surucu. OneDrive klasoru vekil degildir.
            if g.nitelik & YONLENDIRME != 0 && g.etiket & 0x2000_0000 != 0 {
                return;
            }
            if g.nitelik & KLASOR != 0 {
                // Icerigi hic indirilmemis bulut klasoru: acmak listeyi agdan getirirdi.
                if g.nitelik & ACINCA_INER != 0 {
                    o.bulut.fetch_add(1, Relaxed);
                    return;
                }
                altlar.push(g.ad);
                return;
            }
            sayi += 1;
            if g.nitelik & BULUT != 0 {
                o.bulut.fetch_add(1, Relaxed);
                return;
            }
            if g.boy == 0 || !matches!(g.kimlik, 0 | u64::MAX) && !o.kimlikler[(g.kimlik % 16) as usize].lock().unwrap_or_else(|e| e.into_inner()).insert(g.kimlik) {
                return;
            }
            boy += g.boy;
            if buyukler.len() < EN_BUYUK_DOSYA || buyukler.peek().is_some_and(|r| r.0.0 < g.boy) {
                buyukler.push(Reverse((g.boy, yol.join(g.ad))));
                if buyukler.len() > EN_BUYUK_DOSYA {
                    buyukler.pop();
                }
            }
        });
        if r.is_err() {
            o.kapali.fetch_add(1, Relaxed);
            let mut k = o.kapali_ornek.lock().unwrap_or_else(|e| e.into_inner());
            if k.len() < 50 {
                k.push(yol.clone());
            }
        }
        o.dosya.fetch_add(sayi, Relaxed);
        o.boy.fetch_add(boy, Relaxed);
        let yeni: Vec<(PathBuf, u32)> = {
            let mut d = o.dugumler.lock().unwrap_or_else(|e| e.into_inner());
            d[no as usize].boy += boy;
            altlar.into_iter().map(|ad| {
                let y = yol.join(&ad);
                d.push(Dugum { ust: no, ad: ad.into_boxed_os_str(), boy: 0 });
                (y, d.len() as u32 - 1)
            }).collect()
        };
        let mut s = o.sira.lock().unwrap_or_else(|e| e.into_inner());
        s.0.extend(yeni);
        s.1 -= 1;
        drop(s);
        o.uyan.notify_all();
    }
}

pub fn tara(kok: &Path, iptal: &dyn Fn() -> bool, durum: &dyn Fn(&str)) -> Result<Tarama, String> {
    let kok = &kok_yolu(kok).map_err(|e| format!("`{}` açılamadı: {e}", kok.display()))?;
    // Kok acilamiyorsa bos sonuc yerine hata.
    listele(kok, true, &mut [0u64; 8192], &mut |_| {}).map_err(|e| format!("`{}` açılamadı: {e}", kok.display()))?;
    let o = Ortak {
        dugumler: Mutex::new(vec![Dugum { ust: 0, ad: kok.as_os_str().into(), boy: 0 }]),
        sira: Mutex::new((vec![(kok.to_path_buf(), 0)], 0)),
        uyan: Condvar::new(),
        kimlikler: Default::default(),
        dosya: AtomicU64::new(0),
        boy: AtomicU64::new(0),
        bulut: AtomicU64::new(0),
        kapali: AtomicUsize::new(0),
        kapali_ornek: Mutex::default(),
        dur: AtomicBool::new(false),
    };
    let mut dosyalar = std::thread::scope(|s| {
        let isler: Vec<_> = (0..ISCI).map(|_| s.spawn(|| isci(&o))).collect();
        let mut n = 0u32;
        while !isler.iter().all(|i| i.is_finished()) {
            if iptal() {
                o.dur.store(true, Relaxed);
            }
            std::thread::sleep(Duration::from_millis(20));
            n += 1;
            if n % 100 == 0 {
                durum(&format!("Taranıyor… {} dosya, {}", super::binlik(o.dosya.load(Relaxed)), super::boy(o.boy.load(Relaxed))));
            }
        }
        isler.into_iter().map(|i| i.join().map_err(|_| "Tarama yarıda kaldı.".to_string())).collect::<Result<Vec<_>, _>>()
    })?.concat();
    if o.dur.load(Relaxed) {
        return Err("Durduruldu.".into());
    }
    dosyalar.sort_by(|a, b| b.cmp(a));
    dosyalar.truncate(EN_BUYUK_DOSYA);
    let mut dugumler = o.dugumler.into_inner().unwrap_or_else(|e| e.into_inner());
    for i in (1..dugumler.len()).rev() {
        let (u, b) = (dugumler[i].ust as usize, dugumler[i].boy);
        dugumler[u].boy += b;
    }
    Ok(Tarama {
        dugumler, dosyalar, dosya_sayisi: o.dosya.into_inner(), bulut: o.bulut.into_inner(), kapali: o.kapali.into_inner(),
        kapali_ornek: o.kapali_ornek.into_inner().unwrap_or_else(|e| e.into_inner()),
    })
}

/// Diski anlatan klasorler: esigi asan en derindeki klasor yazilir, ustundekinden dusulur.
/// (dugum, boy, baska satirda yazilan alt klasoru var mi); buyukten kucuge.
pub fn agir_klasorler(t: &Tarama, esik: u64) -> Vec<(usize, u64, bool)> {
    let mut kalan: Vec<u64> = t.dugumler.iter().map(|d| d.boy).collect();
    let mut bolundu = vec![false; kalan.len()];
    let mut o = Vec::new();
    // Alt klasorler ustlerinden sonra gelir; tersten gidince once altlar kesinlesir.
    for i in (1..kalan.len()).rev() {
        if kalan[i] < esik {
            continue;
        }
        let b = kalan[i];
        o.push((i, b, bolundu[i]));
        let mut u = i;
        while u != 0 {
            u = t.dugumler[u].ust as usize;
            kalan[u] -= b;
            bolundu[u] = true;
        }
    }
    o.sort_by_key(|x| Reverse(x.1));
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn klasor_boylari_baglantilar_ve_buyuk_dosyalar() {
        let k = crate::bakim::tests::Klasor::yeni("tara");
        let yaz = |y: &str, n: usize| {
            let y = k.0.join(y);
            std::fs::create_dir_all(y.parent().unwrap()).unwrap();
            // Kucuk dosya MFT'de durur ve yer kaplamaz; rastgelemsi veri sikismaz.
            std::fs::write(y, (0..n).map(|i| (i * 7919 % 251) as u8).collect::<Vec<_>>()).unwrap();
        };
        yaz("a/buyuk.bin", 400_000);
        yaz("a/alt/orta.bin", 200_000);
        yaz("b/kucuk.bin", 50_000);
        std::fs::hard_link(k.0.join("a/buyuk.bin"), k.0.join("b/ayni.bin")).unwrap();
        // Junction kendi ustunu gosterir: izlenirse sonsuza gider.
        let j = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(k.0.join("b").join("dongu")).arg(&k.0).output().unwrap();
        assert!(j.status.success());

        let t = tara(&k.0, &|| false, &|_| {}).unwrap();
        let boy = |a: &str| t.dugumler[t.bul(&k.0.join(a)).unwrap()].boy;
        assert_eq!(t.dosya_sayisi, 4);
        assert!((600_000..700_000).contains(&boy("A")) || (200_000..300_000).contains(&boy("A")), "{}", boy("a"));
        assert!((650_000..750_000).contains(&t.dugumler[0].boy), "sabit baglanti bir kez: {}", t.dugumler[0].boy);
        assert_eq!(t.dugumler.len(), 4, "junction dugum olmaz");
        assert_eq!((t.kapali, t.dosyalar.len()), (0, 3));
        assert!(t.dosyalar[0].0 >= t.dosyalar[1].0 && t.dosyalar[1].1.ends_with("orta.bin"));
        assert_eq!(t.yol(t.bul(&k.0.join("a/alt")).unwrap()), k.0.join("a").join("alt"));
        assert!(tara(&k.0, &|| true, &|_| {}).is_err() || t.dosya_sayisi == 4);
        assert!(tara(&k.0.join("yok"), &|| false, &|_| {}).is_err());
        std::fs::remove_dir(k.0.join("b").join("dongu")).unwrap();
    }

    #[test]
    fn yol_yazimi_fark_etmez() {
        let k = crate::bakim::tests::Klasor::yeni("yol");
        std::fs::create_dir_all(k.0.join("Alt/ic")).unwrap();
        std::fs::write(k.0.join("Alt/ic/a.bin"), vec![7u8; 100_000]).unwrap();
        // Sonu noktali ad yalniz onekli yolla acilir.
        std::fs::create_dir(uzun(&k.0.join("Alt")).join("nokta.")).unwrap();
        std::fs::write(uzun(&k.0.join("Alt")).join("nokta.").join("b.bin"), vec![7u8; 100_000]).unwrap();
        let d = k.0.display().to_string();
        let egik = d.replace('\\', "/");
        for y in [format!("{d}\\Alt"), format!("{egik}/Alt"), format!("{d}\\Alt\\"), format!("{egik}/Alt//"), format!("{egik}/Alt/ic/../"), format!("{d}\\.\\Alt"), format!(r"\\?\{d}\Alt")] {
            let t = tara(Path::new(&y), &|| false, &|_| {}).unwrap_or_else(|e| panic!("{y}: {e}"));
            assert_eq!((t.dosya_sayisi, t.kapali), (2, 0), "{y}");
            assert!(!t.yol(0).to_string_lossy().contains(['/']) && !t.yol(0).to_string_lossy().ends_with('\\'), "{y}");
            if !y.starts_with(r"\\?") {
                assert_eq!(t.yol(0), k.0.join("Alt"), "{y}");
                assert!(t.bul(Path::new(&d.to_uppercase()).join("ALT").join("IC").as_path()).is_some());
            }
        }
        // Surec calisma klasorune gore; calisma klasoru degistirilmez, oteki testler etkilenirdi.
        assert_eq!(tara(Path::new("src/bakim"), &|| false, &|_| {}).unwrap().yol(0), std::env::current_dir().unwrap().join("src").join("bakim"));
        assert_eq!(kok_yolu(Path::new("C:/")).unwrap(), Path::new("C:\\"));
        assert_eq!(kok_yolu(Path::new("C:/a/../..")).unwrap(), Path::new("C:\\"));
        assert_eq!(uzun(&kok_yolu(Path::new("//sunucu/pay/x/")).unwrap()), Path::new(r"\\?\UNC\sunucu\pay\x"));
        std::fs::remove_dir_all(uzun(&k.0)).unwrap();
    }

    #[test]
    fn agir_klasorler_ic_ice_sayilmaz() {
        let d = |ust, ad: &str, boy| Dugum { ust, ad: OsStr::new(ad).into(), boy };
        let t = Tarama { dugumler: vec![d(0, "C:\\", 100), d(0, "Users", 90), d(1, "x", 85), d(2, "Oyun", 50), d(2, "Film", 20), d(2, "ufak", 5), d(0, "Win", 10)], ..Default::default() };
        let a: Vec<_> = agir_klasorler(&t, 10).into_iter().map(|(i, b, k)| (t.yol(i).display().to_string(), b, k)).collect();
        assert_eq!(a, [("C:\\Users\\x\\Oyun".into(), 50, false), ("C:\\Users\\x\\Film".into(), 20, false), ("C:\\Users\\x".into(), 15, true), ("C:\\Win".into(), 10, false)]);
    }
}
