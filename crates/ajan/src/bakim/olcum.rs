//! Yavasligin olculmesi: surecler, bellek, disk yuku, acilis programlari. Hicbir seyi degistirmez.
#![cfg(windows)]
use super::{DiskYuk, Olcum, Program};
use std::collections::HashMap;
use std::ffi::c_void;
use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
use std::time::{Duration, Instant};
use windows::core::{HSTRING, PWSTR};
use windows::Win32::Foundation::{ERROR_SUCCESS, HANDLE};
use windows::Win32::System::ProcessStatus::{K32GetPerformanceInfo, PERFORMANCE_INFORMATION};
use windows::Win32::System::Registry::{
    RegCloseKey, RegEnumValueW, RegGetValueW, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY,
    REG_SAM_FLAGS, RRF_RT_REG_BINARY,
};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::UI::Shell::{FOLDERID_CommonStartup, FOLDERID_Startup};

const ORNEK: Duration = Duration::from_millis(1500);

/// `SYSTEM_PROCESS_INFORMATION`. Tek cagri butun surecleri verir; yonetici sureclerini acmak gerekmez.
#[repr(C)]
struct HamSurec {
    sonraki: u32,
    is_parcacigi: u32,
    ozel_bellek: i64,
    disk_hatasi: u32,
    en_cok_parcacik: u32,
    cevrim: u64,
    acilis: i64,
    kullanici: i64,
    cekirdek: i64,
    ad_boy: u16,
    ad_kapasite: u16,
    ad: *const u16,
    oncelik: i32,
    pid: usize,
    ust: usize,
    tutamac: u32,
    oturum: u32,
    anahtar: usize,
    bellek: [usize; 12],
    islem: [i64; 3],
    okunan: i64,
    yazilan: i64,
    oteki: i64,
}

#[link(name = "ntdll")]
extern "system" {
    fn NtQuerySystemInformation(tur: u32, veri: *mut c_void, boy: u32, gereken: *mut u32) -> i32;
}

#[derive(Clone, Default)]
pub(super) struct Surec {
    pub ad: String,
    pub pid: usize,
    pub ust: usize,
    pub acilis: i64,
    /// 100 ns
    pub sure: i64,
    pub bellek: u64,
    pub disk: u64,
    pub hata: u32,
}

fn surecler() -> Result<Vec<Surec>, String> {
    const SUREC: u32 = 5;
    const KUCUK: i32 = 0xC000_0004u32 as i32;
    let mut tampon: Vec<u64> = vec![0; 128 * 1024];
    for _ in 0..5 {
        let mut gereken = 0;
        let boy = tampon.len() * 8;
        let k = unsafe { NtQuerySystemInformation(SUREC, tampon.as_mut_ptr().cast(), boy as u32, &mut gereken) };
        if k == KUCUK {
            tampon.resize(gereken as usize / 8 + 16 * 1024, 0);
            continue;
        }
        if k < 0 {
            return Err(format!("çalışan programlar okunamadı (0x{k:08X})"));
        }
        let mut o = Vec::new();
        let mut yer = 0;
        while yer + size_of::<HamSurec>() <= boy {
            // Kayitlar 8 bayt hizalidir ve adlar ayni tamponun icindedir.
            let h = unsafe { &*tampon.as_ptr().cast::<u8>().add(yer).cast::<HamSurec>() };
            let ad = if h.ad.is_null() { String::new() } else {
                String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(h.ad, h.ad_boy as usize / 2) })
            };
            o.push(Surec {
                ad, pid: h.pid, ust: h.ust, acilis: h.acilis, sure: h.kullanici + h.cekirdek,
                bellek: h.ozel_bellek.max(0) as u64, disk: (h.okunan.max(0) + h.yazilan.max(0)) as u64, hata: h.disk_hatasi,
            });
            if h.sonraki == 0 {
                break;
            }
            yer += h.sonraki as usize;
        }
        return Ok(o);
    }
    Err("çalışan programlar okunamadı".into())
}

/// `DISK_PERFORMANCE`; sureler 100 ns.
#[repr(C)]
#[derive(Default, Clone, Copy)]
struct HamDisk {
    okunan: i64,
    yazilan: i64,
    okuma: i64,
    yazma: i64,
    bos: i64,
    okuma_sayisi: u32,
    yazma_sayisi: u32,
    kuyruk: u32,
    bolunen: u32,
    an: i64,
    aygit: u32,
    yonetici: [u16; 8],
}

fn disk_oku(harf: &str) -> Option<HamDisk> {
    const IOCTL_DISK_PERFORMANCE: u32 = 0x0007_0020;
    let f = std::fs::OpenOptions::new().access_mode(0).share_mode(3).open(format!(r"\\.\{harf}")).ok()?;
    let mut d = HamDisk::default();
    let mut n = 0;
    unsafe {
        DeviceIoControl(HANDLE(f.as_raw_handle()), IOCTL_DISK_PERFORMANCE, None, 0, Some((&raw mut d).cast()), size_of::<HamDisk>() as u32, Some(&mut n), None)
    }.ok()?;
    Some(d)
}

fn disk_yuku(harf: &str, a: HamDisk, b: HamDisk) -> Option<DiskYuk> {
    let sure = b.an - a.an;
    if sure <= 0 {
        return None;
    }
    let is = u64::from(b.okuma_sayisi.wrapping_sub(a.okuma_sayisi)) + u64::from(b.yazma_sayisi.wrapping_sub(a.yazma_sayisi));
    let gecen = (b.okuma - a.okuma + b.yazma - a.yazma).max(0) as f64 / 10_000.0;
    Some(DiskYuk {
        harf: harf.into(),
        mesgul: (100.0 - (b.bos - a.bos) as f64 * 100.0 / sure as f64).clamp(0.0, 100.0),
        kuyruk: b.kuyruk,
        gecikme_ms: if is > 0 { gecen / is as f64 } else { 0.0 },
    })
}

/// Bunlarin baslattigi program ayri programdir.
const KABUK: [&str; 12] = ["", "system", "smss", "csrss", "wininit", "winlogon", "services", "svchost", "explorer", "userinit", "sihost", "lsass"];

pub(super) fn sade(ad: &str) -> String {
    let k = ad.to_lowercase();
    k.strip_suffix(".exe").unwrap_or(&k).to_string()
}

/// Surecleri baslatan programa gore toplar: tarayicinin ya da uygulamanin alt surecleri tek programdir.
pub(super) fn grupla(once: &[Surec], sonra: &[Surec], gecen: Duration, cekirdek: usize) -> Vec<Program> {
    let eski: HashMap<usize, &Surec> = once.iter().map(|s| (s.pid, s)).collect();
    let yeni: HashMap<usize, &Surec> = sonra.iter().map(|s| (s.pid, s)).collect();
    let mut o: HashMap<String, (Program, HashMap<String, (f64, u64)>)> = HashMap::new();
    let tam = gecen.as_nanos() as f64 / 100.0 * cekirdek.max(1) as f64;
    for s in sonra.iter().filter(|s| s.pid != 0) {
        let mut kok = s;
        for _ in 0..32 {
            // PID yeniden kullanilir: ust surec cocugundan sonra acildiysa gercek ust degildir.
            match yeni.get(&kok.ust).filter(|u| u.pid != 0 && u.pid != kok.pid && u.acilis <= kok.acilis && !KABUK.contains(&sade(&u.ad).as_str())) {
                Some(u) if !KABUK.contains(&sade(&kok.ad).as_str()) => kok = u,
                _ => break,
            }
        }
        let e = eski.get(&s.pid).filter(|e| e.acilis == s.acilis);
        let cpu = (s.sure - e.map_or(0, |e| e.sure)).max(0) as f64 * 100.0 / tam.max(1.0);
        let disk = (s.disk.saturating_sub(e.map_or(0, |e| e.disk)) as f64 / gecen.as_secs_f64().max(0.001)) as u64;
        let (p, alt) = o.entry(sade(&kok.ad)).or_default();
        p.cpu += cpu;
        p.bellek += s.bellek;
        p.disk += disk;
        p.adet += 1;
        let a = alt.entry(sade(&s.ad)).or_default();
        a.0 += cpu;
        a.1 += s.bellek;
    }
    o.into_iter().map(|(ad, (mut p, alt))| {
        // Asil yuk alt programdaysa o da soylenir: "claude (içinde en çok rustc)".
        let pay = |a: &(f64, u64)| a.0 / p.cpu.max(1.0) + a.1 as f64 / p.bellek.max(1) as f64;
        p.icinde = alt.iter().max_by(|a, b| pay(a.1).total_cmp(&pay(b.1))).map(|a| a.0.clone()).filter(|a| *a != ad);
        p.ad = ad;
        p
    }).collect()
}

struct Anahtar(HKEY);
impl Drop for Anahtar {
    fn drop(&mut self) {
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

fn anahtar(kok: HKEY, yol: &str, gorunum: REG_SAM_FLAGS) -> Option<Anahtar> {
    let mut h = HKEY::default();
    (unsafe { RegOpenKeyExW(kok, &HSTRING::from(yol), 0, KEY_READ | gorunum, &mut h) } == ERROR_SUCCESS).then_some(Anahtar(h))
}

fn deger_adlari(a: &Anahtar) -> Vec<String> {
    let mut o = Vec::new();
    for i in 0..500 {
        let mut ad = vec![0u16; 16384];
        let mut boy = ad.len() as u32;
        if unsafe { RegEnumValueW(a.0, i, PWSTR(ad.as_mut_ptr()), &mut boy, None, None, None, None) } != ERROR_SUCCESS {
            break;
        }
        o.push(String::from_utf16_lossy(&ad[..boy as usize]));
    }
    o.retain(|a| !a.is_empty());
    o
}

/// Gorev Yoneticisi'nde kapatilmis mi? Ilk baytin tek olmasi "devre disi" demektir.
pub(crate) fn kapali(kok: HKEY, tur: &str, ad: &str) -> bool {
    let yol = format!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\{tur}");
    let mut b = [0u8; 64];
    let mut n = b.len() as u32;
    let k = unsafe { RegGetValueW(kok, &HSTRING::from(yol), &HSTRING::from(ad), RRF_RT_REG_BINARY, None, Some(b.as_mut_ptr().cast()), Some(&mut n)) };
    k == ERROR_SUCCESS && n > 0 && b[0] & 1 == 1
}

pub(super) fn acilis_programlari() -> Vec<String> {
    const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    let mut o = Vec::new();
    for (kok, gorunum, tur) in [
        (HKEY_CURRENT_USER, KEY_WOW64_64KEY, "Run"),
        (HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY, "Run"),
        (HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY, "Run32"),
    ] {
        if let Some(a) = anahtar(kok, RUN, gorunum) {
            o.extend(deger_adlari(&a).into_iter().filter(|ad| !kapali(kok, tur, ad)));
        }
    }
    for (kok, k) in [(HKEY_CURRENT_USER, super::bilinen(&FOLDERID_Startup)), (HKEY_LOCAL_MACHINE, super::bilinen(&FOLDERID_CommonStartup))] {
        for g in k.and_then(|k| std::fs::read_dir(k).ok()).into_iter().flatten().flatten() {
            let ad = g.file_name().to_string_lossy().into_owned();
            if !ad.eq_ignore_ascii_case("desktop.ini") && !kapali(kok, "StartupFolder", &ad) {
                o.push(ad.trim_end_matches(".lnk").to_string());
            }
        }
    }
    o.sort_by_key(|a| a.to_lowercase());
    o.dedup_by_key(|a| a.to_lowercase());
    o
}

fn yeniden_baslatma_bekliyor() -> bool {
    [
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Component Based Servicing\RebootPending",
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update\RebootRequired",
    ].iter().any(|y| anahtar(HKEY_LOCAL_MACHINE, y, KEY_WOW64_64KEY).is_some())
}

pub(super) fn olc(iptal: &dyn Fn() -> bool) -> Result<Olcum, String> {
    let doluluk = crate::sistem::diskler_sorgula();
    let disk_once: Vec<_> = doluluk.iter().map(|d| (d.id.clone(), disk_oku(&d.id))).collect();
    let once = surecler()?;
    let bas = Instant::now();
    while bas.elapsed() < ORNEK {
        if iptal() {
            return Err("Durduruldu.".into());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let sonra = surecler()?;
    let gecen = bas.elapsed();
    let mut o = Olcum { olculemeyen: vec!["işlemci sıcaklığı (Windows bunu programlara vermiyor)"], ..Default::default() };
    for (h, a) in disk_once {
        match a.and_then(|a| disk_yuku(&h, a, disk_oku(&h)?)) {
            Some(y) => o.diskler.push(y),
            None if h.starts_with(&super::sistem_surucusu()) => o.olculemeyen.push("disk yoğunluğu"),
            None => {}
        }
    }
    let cekirdek = std::thread::available_parallelism().map_or(1, |n| n.get());
    let bosta = |l: &[Surec]| l.iter().find(|s| s.pid == 0).map_or(0, |s| s.sure);
    let tam = gecen.as_nanos() as f64 / 100.0 * cekirdek as f64;
    o.cpu = (100.0 - (bosta(&sonra) - bosta(&once)) as f64 * 100.0 / tam).clamp(0.0, 100.0);
    o.programlar = grupla(&once, &sonra, gecen, cekirdek);
    let eski: HashMap<usize, u32> = once.iter().map(|s| (s.pid, s.hata)).collect();
    let hata: u64 = sonra.iter().filter_map(|s| Some(u64::from(s.hata.wrapping_sub(*eski.get(&s.pid)?)))).filter(|n| *n < 1 << 31).sum();
    o.sayfa_hatasi = (hata as f64 / gecen.as_secs_f64()) as u64;
    let mut p = PERFORMANCE_INFORMATION::default();
    if unsafe { K32GetPerformanceInfo(&mut p, size_of::<PERFORMANCE_INFORMATION>() as u32) }.as_bool() {
        let b = |n: usize| n as u64 * p.PageSize as u64;
        (o.ram, o.ram_bos, o.ayrilan, o.ayrilan_sinir) = (b(p.PhysicalTotal), b(p.PhysicalAvailable), b(p.CommitTotal), b(p.CommitLimit));
    } else {
        o.olculemeyen.push("bellek");
    }
    o.doluluk = doluluk;
    o.gpu = crate::sistem::gpu_sorgula();
    if o.gpu.is_none() {
        o.olculemeyen.push("ekran kartı (yalnız NVIDIA okunabiliyor)");
    }
    o.pilde = crate::sistem::pil_sorgula().is_some_and(|p| p.contains("Pilde"));
    o.acilis = acilis_programlari();
    o.yeniden = yeniden_baslatma_bekliyor();
    o.acik_gun = unsafe { GetTickCount64() } as f64 / 86_400_000.0;
    Ok(o)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(ad: &str, pid: usize, ust: usize, acilis: i64, sure: i64, mb: u64) -> Surec {
        Surec { ad: ad.into(), pid, ust, acilis, sure, bellek: mb << 20, ..Default::default() }
    }

    #[test]
    fn alt_surecler_programa_toplanir() {
        let once = vec![s("", 0, 0, 0, 0, 0), s("explorer.exe", 10, 4, 1, 0, 50), s("Teams.exe", 20, 10, 2, 100, 100), s("msedgewebview2.exe", 21, 20, 3, 0, 900), s("a.exe", 30, 31, 5, 0, 1)];
        let mut sonra = once.clone();
        // 1 sn, 2 cekirdek: 10_000_000 birim tek cekirdegin tamami.
        sonra[3].sure = 10_000_000;
        sonra.push(s("b.exe", 31, 10, 9, 0, 1));
        let g = grupla(&once, &sonra, Duration::from_secs(1), 2);
        let al = |a: &str| g.iter().find(|p| p.ad == a).unwrap();
        let t = al("teams");
        assert_eq!((t.adet, t.bellek >> 20, t.icinde.as_deref()), (2, 1000, Some("msedgewebview2")));
        assert!((t.cpu - 50.0).abs() < 0.1);
        assert_eq!(al("explorer").adet, 1);
        assert_eq!(al("a").adet, 1, "cocugundan sonra acilan surec ust sayilmaz");
        assert!(g.iter().all(|p| !p.ad.is_empty()));
    }

    #[test]
    fn disk_yuku_hesabi() {
        let a = HamDisk { an: 0, ..Default::default() };
        let b = HamDisk { an: 10_000_000, bos: 2_500_000, okuma: 1_000_000, okuma_sayisi: 10, kuyruk: 3, ..Default::default() };
        let y = disk_yuku("C:", a, b).unwrap();
        assert_eq!((y.mesgul, y.gecikme_ms, y.kuyruk), (75.0, 10.0, 3));
        assert!(disk_yuku("C:", b, b).is_none());
    }

    #[test]
    fn yapi_boylari_windows_ile_ayni() {
        assert_eq!(size_of::<HamDisk>(), 88);
        #[cfg(target_pointer_width = "64")]
        assert_eq!(size_of::<HamSurec>(), 256);
        assert!(surecler().unwrap().iter().any(|s| s.pid == std::process::id() as usize && s.bellek > 0));
    }
}
