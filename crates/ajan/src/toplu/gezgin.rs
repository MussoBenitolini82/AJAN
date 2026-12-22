//! Windows'a özel parçalar: Explorer'daki seçim, ezmeyen taşıma, Geri Dönüşüm Kutusu, yerel saat.
use std::path::{Path, PathBuf};

/// Hedef doluysa hata verir; bakıp sonra taşımak arada gelen dosyayı ezebilirdi.
#[cfg(windows)]
pub fn ezmeden_tasi(eski: &Path, yeni: &Path) -> std::io::Result<()> {
    use windows::Win32::Storage::FileSystem::{MoveFileExW, MOVE_FILE_FLAGS};
    unsafe { MoveFileExW(&uzun_yol(eski), &uzun_yol(yeni), MOVE_FILE_FLAGS(0)) }
        .map_err(|e| std::io::Error::from_raw_os_error(e.code().0 & 0xFFFF))
}

#[cfg(not(windows))]
pub fn ezmeden_tasi(eski: &Path, yeni: &Path) -> std::io::Result<()> {
    // Yalnız harf farkı: büyük/küçük harf ayırmayan diskte hedef, dosyanın kendisidir.
    if std::fs::symlink_metadata(yeni).is_ok() && crate::araclar::kucuk_yol(eski) != crate::araclar::kucuk_yol(yeni) {
        return Err(std::io::ErrorKind::AlreadyExists.into());
    }
    std::fs::rename(eski, yeni)
}

/// 260 karakteri aşan yollar yalnız `\\?\` önekiyle açılır.
#[cfg(windows)]
fn uzun_yol(p: &Path) -> windows::core::HSTRING {
    let s = p.to_string_lossy();
    if s.len() < 240 || s.starts_with(r"\\?\") {
        return crate::kisayol::genis(p);
    }
    let s = s.replace('/', "\\");
    crate::kisayol::genis(Path::new(&match s.strip_prefix(r"\\") {
        Some(ag) => format!(r"\\?\UNC\{ag}"),
        None => format!(r"\\?\{s}"),
    }))
}

/// Taşıma tek adımda (kopyalamadan) yapılabilir mi?
#[cfg(windows)]
pub fn ayni_surucu(a: &Path, b: &Path) -> bool {
    use windows::Win32::Storage::FileSystem::GetVolumePathNameW;
    let kok = |p: &Path| {
        // Bağlantılı klasör başka sürücüyü gösterebilir.
        let p = p.ancestors().find_map(|a| std::fs::canonicalize(a).ok())?;
        let mut t = [0u16; 1024];
        unsafe { GetVolumePathNameW(&crate::kisayol::genis(&p), &mut t) }.ok()?;
        Some(String::from_utf16_lossy(&t[..t.iter().position(|c| *c == 0)?]).to_lowercase())
    };
    matches!((kok(a), kok(b)), (Some(x), Some(y)) if x == y)
}

#[cfg(not(windows))]
pub fn ayni_surucu(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let no = |p: &Path| p.ancestors().find_map(|a| std::fs::metadata(a).ok()).map(|m| m.dev());
    matches!((no(a), no(b)), (Some(x), Some(y)) if x == y)
}

/// Bitmemiş kopyada `Interrupted` döner; hedef kalmaz. Tarih, öznitelik ve öteki akışlar (internetten
/// indi işareti gibi) da kopyalanır.
#[cfg(windows)]
pub fn kopyala(kaynak: &Path, hedef: &Path, iptal: &dyn Fn() -> bool) -> std::io::Result<()> {
    use std::ffi::c_void;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{CopyFileExW, LPPROGRESS_ROUTINE_CALLBACK_REASON};
    const DEVAM: u32 = 0;
    const DUR: u32 = 1;
    const VARSA_YAZMA: u32 = 1;
    // Windows bunu her parçadan sonra çağırır.
    unsafe extern "system" fn parca(
        _: i64, _: i64, _: i64, _: i64, _: u32, _: LPPROGRESS_ROUTINE_CALLBACK_REASON, _: HANDLE, _: HANDLE, veri: *const c_void,
    ) -> u32 {
        let iptal = unsafe { *(veri as *const &dyn Fn() -> bool) };
        if iptal() { DUR } else { DEVAM }
    }
    let veri = &iptal as *const &dyn Fn() -> bool as *const c_void;
    unsafe { CopyFileExW(&uzun_yol(kaynak), &uzun_yol(hedef), Some(parca), Some(veri), None, VARSA_YAZMA) }.map_err(|e| {
        const ERROR_REQUEST_ABORTED: i32 = 1235;
        match e.code().0 & 0xFFFF {
            ERROR_REQUEST_ABORTED => std::io::ErrorKind::Interrupted.into(),
            kod => std::io::Error::from_raw_os_error(kod),
        }
    })
}

#[cfg(not(windows))]
pub fn kopyala(kaynak: &Path, hedef: &Path, iptal: &dyn Fn() -> bool) -> std::io::Result<()> {
    use std::io::{Read, Write};
    let mut x = std::fs::File::open(kaynak)?;
    let mut y = std::fs::OpenOptions::new().write(true).create_new(true).open(hedef)?;
    let mut p = vec![0u8; 1 << 20];
    let mut is = || loop {
        if iptal() {
            return Err(std::io::ErrorKind::Interrupted.into());
        }
        match x.read(&mut p)? {
            0 => return std::fs::set_permissions(hedef, x.metadata()?.permissions()),
            n => y.write_all(&p[..n])?,
        }
    };
    is().inspect_err(|_| {
        let _ = std::fs::remove_file(hedef);
    })
}

pub struct CopHatasi {
    pub ne: String,
    /// Dosya kullanımda gibi; sonra yeniden denenebilir.
    pub gecici: bool,
}

/// Ajan'ın ürettiği dosyayı Geri Dönüşüm Kutusu'na koyar; kutu yoksa dosyaya dokunmaz.
#[cfg(all(windows, not(test)))]
pub fn copa_at(yol: &Path) -> Result<(), CopHatasi> {
    copa_at_gercek(yol)
}

/// Testler kullanıcının Geri Dönüşüm Kutusu'na dosya koymasın.
#[cfg(test)]
pub fn copa_at(yol: &Path) -> Result<(), CopHatasi> {
    std::fs::remove_file(yol).map_err(|e| CopHatasi { ne: e.to_string(), gecici: true })
}

#[cfg(all(not(windows), not(test)))]
pub fn copa_at(_: &Path) -> Result<(), CopHatasi> {
    Err(CopHatasi { ne: "bu sistemde çöp kutusuna taşınamıyor; dosyayı kendin sil".into(), gecici: false })
}

#[cfg(windows)]
fn copa_at_gercek(yol: &Path) -> Result<(), CopHatasi> {
    crate::bakim::cop::dosya_at(yol).map_err(|(ne, gecici)| CopHatasi { ne, gecici })
}

/// Yerel saatle (yıl, ay, gün, saat, dakika, saniye).
pub type An = (u32, u32, u32, u32, u32, u32);

#[cfg(windows)]
pub fn yerel_an(nano: u64) -> Option<An> {
    #[link(name = "kernel32")]
    extern "system" {
        fn FileTimeToSystemTime(ft: *const u64, st: *mut [u16; 8]) -> i32;
        fn SystemTimeToTzSpecificLocalTime(dilim: *const std::ffi::c_void, utc: *const std::ffi::c_void, yerel: *mut std::ffi::c_void) -> i32;
    }
    // FILETIME: 1601'den beri 100 ns.
    let ft = nano / 100 + 116_444_736_000_000_000;
    let (mut utc, mut y) = ([0u16; 8], [0u16; 8]);
    if unsafe { FileTimeToSystemTime(&ft, &mut utc) } == 0
        || unsafe { SystemTimeToTzSpecificLocalTime(std::ptr::null(), utc.as_ptr().cast(), y.as_mut_ptr().cast()) } == 0
    {
        return None;
    }
    let [yil, ay, _, gun, sa, dk, sn, _] = y.map(u32::from);
    Some((yil, ay, gun, sa, dk, sn))
}

/// Windows dışında UTC.
#[cfg(not(windows))]
pub fn yerel_an(nano: u64) -> Option<An> {
    let sn = nano / 1_000_000_000;
    let g = (sn % 86_400) as u32;
    let z = sn / 86_400 + 719_468;
    let (era, doe) = (z / 146_097, z % 146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let ay = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let yil = (yoe + era * 400) as u32 + (ay <= 2) as u32;
    Some((yil, ay, (doy - (153 * mp + 2) / 5 + 1) as u32, g / 3600, g / 60 % 60, g % 60))
}

#[cfg(not(windows))]
pub fn secili_dosyalar() -> Result<Vec<PathBuf>, String> {
    Err("Seçili dosyalar yalnız Windows'ta okunabiliyor; klasörü ya da dosyaları yaz.".into())
}

/// En öndeki Explorer penceresinde (etkin sekmede) seçili dosyalar; orada seçim yoksa masaüstündekiler.
#[cfg(windows)]
pub fn secili_dosyalar() -> Result<Vec<PathBuf>, String> {
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE};
    let _com = crate::kisayol::Com::baslat(COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE)?;
    let secim = win::secim().map_err(|e| format!("Explorer'daki seçim okunamadı: {}", crate::kisayol::hata(&e)))?;
    let dosyalar: Vec<PathBuf> = secim.into_iter().filter(|p| p.is_file()).collect();
    if dosyalar.is_empty() {
        return Err("Explorer'da seçili dosya yok. Dosyaları seçip yeniden dene.".into());
    }
    Ok(dosyalar)
}

#[cfg(windows)]
mod win {
    use std::path::PathBuf;
    use windows::core::{w, Interface, Result, PCWSTR, VARIANT};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, IDispatch, IServiceProvider, CLSCTX_LOCAL_SERVER};
    use windows::Win32::UI::Shell::{
        IFolderView, IShellBrowser, IShellItemArray, IShellWindows, SID_STopLevelBrowser, ShellWindows, SIGDN_FILESYSPATH,
        SVGIO_FLAG_VIEWORDER, SVGIO_SELECTION, SWC_DESKTOP, SWFO_NEEDDISPATCH,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowExW, GetAncestor, GetClassNameW, GetTopWindow, GetWindow, IsIconic, IsWindowVisible, GA_ROOT, GW_HWNDNEXT,
    };

    fn ondeki_explorer() -> Option<HWND> {
        unsafe {
            let mut h = GetTopWindow(None).ok()?;
            for _ in 0..10_000 {
                let mut ad = [0u16; 64];
                let n = GetClassNameW(h, &mut ad) as usize;
                if String::from_utf16_lossy(&ad[..n]) == "CabinetWClass" && IsWindowVisible(h).as_bool() && !IsIconic(h).as_bool() {
                    return Some(h);
                }
                h = GetWindow(h, GW_HWNDNEXT).ok()?;
            }
            None
        }
    }

    fn tarayici(d: &IDispatch) -> Result<IShellBrowser> {
        unsafe { d.cast::<IServiceProvider>()?.QueryService(&SID_STopLevelBrowser) }
    }

    fn secilenler(b: &IShellBrowser) -> Result<Vec<PathBuf>> {
        unsafe {
            let g: IFolderView = b.QueryActiveShellView()?.cast()?;
            // Seçim boşsa Items hata döndürür.
            if g.ItemCount(SVGIO_SELECTION)? == 0 {
                return Ok(vec![]);
            }
            let l: IShellItemArray = g.Items(SVGIO_SELECTION | SVGIO_FLAG_VIEWORDER)?;
            let mut v = vec![];
            for i in 0..l.GetCount()? {
                // Bilgisayar, telefon gibi yolu olmayan öğeler atlanır.
                let Ok(ad) = l.GetItemAt(i)?.GetDisplayName(SIGDN_FILESYSPATH) else { continue };
                let s = ad.to_string();
                CoTaskMemFree(Some(ad.0 as *const _));
                v.extend(s.ok().map(PathBuf::from));
            }
            Ok(v)
        }
    }

    pub fn secim() -> Result<Vec<PathBuf>> {
        unsafe {
            let pencereler: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_LOCAL_SERVER)?;
            if let Some(on) = ondeki_explorer() {
                // Windows 11: her sekme ayrı kayıttır, etkin olan ilk ShellTabWindowClass'tır.
                let sekme = FindWindowExW(on, None, w!("ShellTabWindowClass"), PCWSTR::null()).ok();
                for i in 0..pencereler.Count()? {
                    let Ok(b) = pencereler.Item(&VARIANT::from(i)).and_then(|d| tarayici(&d)) else { continue };
                    let Ok(h) = b.GetWindow() else { continue };
                    if GetAncestor(h, GA_ROOT) == on && sekme.is_none_or(|s| s == h || h == on) {
                        let v = secilenler(&b)?;
                        if !v.is_empty() {
                            return Ok(v);
                        }
                    }
                }
            }
            let (bos, mut h) = (VARIANT::default(), 0);
            match pencereler.FindWindowSW(&bos, &bos, SWC_DESKTOP, &mut h, SWFO_NEEDDISPATCH) {
                Ok(d) => secilenler(&tarayici(&d)?),
                Err(_) => Ok(vec![]),
            }
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn tasima_var_olani_ezmez() {
        let a = super::super::kaynak::testler::Alan::yeni("ezme");
        let (x, y) = (a.yaz("x", "1"), a.yaz("y", "2"));
        assert_eq!(ezmeden_tasi(&x, &y).unwrap_err().kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!((a.oku("x"), a.oku("y")), ("1".into(), "2".into()));
        // Yalnız harf farkı.
        ezmeden_tasi(&x, &a.0.join("X")).unwrap();
        assert_eq!(super::super::kaynak::testler::adlar(&a.0), ["X", "y"]);
        assert!(ayni_surucu(&a.0, &a.0.join("olmayan")));
        // 260 karakteri aşan yol.
        let uzun = a.0.join("k".repeat(120)).join("m".repeat(120));
        std::fs::create_dir_all(&uzun).unwrap();
        ezmeden_tasi(&y, &uzun.join("z.txt")).unwrap();
        assert!(uzun.join("z.txt").exists());
    }

    #[test]
    fn kopya_ek_akis_ve_oznitelikle_gelir_ortada_durur() {
        use std::os::windows::fs::MetadataExt;
        let a = super::super::kaynak::testler::Alan::yeni("kopya");
        let x = a.yaz("ilk", vec![7u8; 8 << 20]);
        std::fs::write(a.0.join("ilk:Zone.Identifier"), "ZoneId=3").unwrap();
        let tarih = std::fs::metadata(&x).unwrap().modified().unwrap();
        let mut izin = std::fs::metadata(&x).unwrap().permissions();
        izin.set_readonly(true);
        std::fs::set_permissions(&x, izin.clone()).unwrap();
        let y = a.0.join("son");
        kopyala(&x, &y, &|| false).unwrap();
        let m = std::fs::metadata(&y).unwrap();
        assert!(m.file_attributes() & 1 == 1 && m.len() == 8 << 20 && m.modified().unwrap() == tarih);
        assert_eq!(a.oku("son:Zone.Identifier"), "ZoneId=3");
        assert_eq!(kopyala(&x, &y, &|| false).unwrap_err().kind(), std::io::ErrorKind::AlreadyExists);
        // İlk parçalardan sonra durur, yarım dosya kalmaz.
        let n = std::cell::Cell::new(0);
        let iptal = || {
            n.set(n.get() + 1);
            n.get() == 3
        };
        assert_eq!(kopyala(&x, &a.0.join("z"), &iptal).unwrap_err().kind(), std::io::ErrorKind::Interrupted);
        assert!(!a.0.join("z").exists() && n.get() == 3);
        izin.set_readonly(false);
        for p in [&x, &y] {
            std::fs::set_permissions(p, izin.clone()).unwrap();
        }
    }

    #[test]
    fn yerel_saat_gecerli() {
        let (y, a, g, ..) = yerel_an(1_714_731_012_000_000_000).unwrap();
        assert!((y, a) == (2024, 5) && (2..=4).contains(&g));
    }

    /// Gerçek Explorer'ı okur: `cargo test ... secimi_oku -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn secimi_oku() {
        println!("{:?}", secili_dosyalar());
    }

    /// Kullanıcının Geri Dönüşüm Kutusu'na küçük bir dosya koyar.
    #[test]
    #[ignore]
    fn cope_gider() {
        let a = super::super::kaynak::testler::Alan::yeni("cop");
        let x = a.yaz("ajan-deneme.txt", "deneme");
        assert!(copa_at_gercek(&x).is_ok());
        assert!(!x.exists());
    }
}
