//! Windows kisayolu (`.lnk`) olusturma: `IShellLinkW` + `IPersistFile`, ek surec acmadan.
//! Masaustu ve Programlar klasorleri `SHGetKnownFolderPath` ile bulunur (OneDrive yonlendirmesi dahil).
#![cfg(windows)]

use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use windows::core::{Interface, GUID, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HANDLE, RPC_E_CHANGED_MODE};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, IPersistFile, CLSCTX_INPROC_SERVER, COINIT,
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, STGM_READWRITE,
};
use windows::Win32::UI::Shell::{
    FOLDERID_Desktop, FOLDERID_Programs, IShellLinkW, SHGetKnownFolderPath, ShellLink, KF_FLAG_DEFAULT,
};

/// Is parcaciginda COM'u acar, dusunce dengeli kapatir.
pub struct Com {
    kapat: bool,
}

impl Com {
    pub fn baslat(tur: COINIT) -> Result<Self, String> {
        let hr = unsafe { CoInitializeEx(None, tur) };
        if hr == RPC_E_CHANGED_MODE {
            // COM bu iste baska turde zaten acik: kullanilir ama bizim kapatma hakkimiz yok.
            return Ok(Self { kapat: false });
        }
        // S_OK ya da S_FALSE: ikisi de CoUninitialize ile dengelenmeli.
        hr.ok().map_err(|e| format!("Windows COM başlatılamadı: {}", hata(&e)))?;
        Ok(Self { kapat: true })
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.kapat {
            unsafe { CoUninitialize() };
        }
    }
}

/// Windows hatasini okunur ve kodlu metne cevirir.
pub fn hata(e: &windows::core::Error) -> String {
    let ileti = e.message();
    let ileti = ileti.trim();
    if ileti.is_empty() {
        format!("0x{:08X}", e.code().0)
    } else {
        format!("{ileti} (0x{:08X})", e.code().0)
    }
}

/// Yolu, gecersiz UTF-16 dahil kayipsiz olarak Windows dizgisine cevirir.
pub fn genis(yol: &Path) -> HSTRING {
    let birimler: Vec<u16> = yol.as_os_str().encode_wide().collect();
    HSTRING::from_wide(&birimler).unwrap_or_default()
}

/// Kisayolu olusturur; dosya zaten varsa `WScript.Shell` gibi onu yukleyip yalniz verilen alanlari degistirir.
pub fn olustur(kisayol: &Path, hedef: &Path, calisma_dizini: &Path, aciklama: Option<&str>) -> Result<(), String> {
    let _com = Com::baslat(COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE)?;
    let yol = genis(kisayol);
    let yaz = || -> windows::core::Result<()> {
        unsafe {
            let mut link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            if kisayol.is_file() && link.cast::<IPersistFile>()?.Load(&yol, STGM_READWRITE).is_err() {
                // Bozuk eski kisayol: temiz nesneyle bastan yazilir.
                link = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            }
            link.SetPath(&genis(hedef))?;
            link.SetWorkingDirectory(&genis(calisma_dizini))?;
            if let Some(a) = aciklama {
                link.SetDescription(&HSTRING::from(a))?;
            }
            link.cast::<IPersistFile>()?.Save(PCWSTR(yol.as_ptr()), true)
        }
    };
    yaz().map_err(|e| format!("`{}` yazılamadı: {}", kisayol.display(), hata(&e)))
}

fn bilinen_klasor(kimlik: &GUID, ad: &str) -> Result<PathBuf, String> {
    unsafe {
        let p = SHGetKnownFolderPath(kimlik, KF_FLAG_DEFAULT, HANDLE::default())
            .map_err(|e| format!("{ad} klasörü bulunamadı: {}", hata(&e)))?;
        let yol = PathBuf::from(OsString::from_wide(p.as_wide()));
        CoTaskMemFree(Some(p.0 as *const _));
        Ok(yol)
    }
}

pub fn masaustu() -> Result<PathBuf, String> {
    bilinen_klasor(&FOLDERID_Desktop, "Masaüstü")
}

pub fn programlar() -> Result<PathBuf, String> {
    bilinen_klasor(&FOLDERID_Programs, "Başlat menüsü")
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, STGM_READ};

    struct Gecici(PathBuf);

    impl Gecici {
        fn yeni(ad: &str) -> Self {
            let k = std::env::temp_dir().join(format!("ajan_kisayol_{ad}_{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&k);
            std::fs::create_dir_all(&k).unwrap();
            // Gecici klasor kisa adla (RUNNER~1) gelebilir; kisayol hedefi uzun adla okunur.
            Self(crate::bakim::sade_yol(&std::fs::canonicalize(k).unwrap()))
        }
    }

    impl Drop for Gecici {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn metin(b: &[u16]) -> String {
        String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())])
    }

    /// (hedef, calisma dizini, aciklama, argumanlar)
    fn oku(yol: &Path) -> (String, String, String, String) {
        let _com = Com::baslat(COINIT_APARTMENTTHREADED).unwrap();
        unsafe {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
            link.cast::<IPersistFile>().unwrap().Load(&genis(yol), STGM_READ).unwrap();
            let mut b = [[0u16; 1024]; 4];
            link.GetPath(&mut b[0], std::ptr::null_mut(), 0).unwrap();
            link.GetWorkingDirectory(&mut b[1]).unwrap();
            link.GetDescription(&mut b[2]).unwrap();
            link.GetArguments(&mut b[3]).unwrap();
            (metin(&b[0]), metin(&b[1]), metin(&b[2]), metin(&b[3]))
        }
    }

    #[test]
    fn kisayol_turkce_bosluk_ve_kesme_isaretli_yolda_geri_okunur() {
        let g = Gecici::yeni("oku");
        let dizin = g.0.join("Şule'nin Çalışma ’Klasörü’ ığİ");
        std::fs::create_dir_all(&dizin).unwrap();
        let exe = dizin.join("ajan deneme.exe");
        std::fs::write(&exe, b"").unwrap();
        let lnk = dizin.join("Ajan.lnk");

        olustur(&lnk, &exe, &dizin, Some("Ajan - Windows baslangic kisayolu")).unwrap();
        let (h, d, a, arg) = oku(&lnk);
        assert_eq!(h, exe.to_string_lossy());
        assert_eq!(d, dizin.to_string_lossy());
        assert_eq!(a, "Ajan - Windows baslangic kisayolu");
        assert_eq!(arg, "");

        // Ustune yazmada hedef yenilenir, verilmeyen alan korunur.
        let yeni = dizin.join("yeni.exe");
        std::fs::write(&yeni, b"").unwrap();
        olustur(&lnk, &yeni, &dizin, None).unwrap();
        let (h, _, a, _) = oku(&lnk);
        assert_eq!(h, yeni.to_string_lossy());
        assert_eq!(a, "Ajan - Windows baslangic kisayolu");

        // Bozuk eski dosya yenisiyle degisir.
        std::fs::write(&lnk, b"bozuk").unwrap();
        olustur(&lnk, &exe, &dizin, None).unwrap();
        assert_eq!(oku(&lnk).0, exe.to_string_lossy());
    }

    #[test]
    fn mta_is_parcaciginda_calisir_ve_com_dengeli_kalir() {
        let g = Gecici::yeni("mta");
        let k = g.0.clone();
        std::thread::spawn(move || {
            let _mta = Com::baslat(COINIT_MULTITHREADED).unwrap();
            assert!(!Com::baslat(COINIT_APARTMENTTHREADED).unwrap().kapat);
            let lnk = k.join("Ajan.lnk");
            olustur(&lnk, &k.join("ajan.exe"), &k, None).unwrap();
            // Dis COM hala acik olmali: S_FALSE, yani dengelenmesi gereken ikinci acilis.
            assert!(Com::baslat(COINIT_MULTITHREADED).unwrap().kapat);
            assert!(lnk.is_file());
        })
        .join()
        .unwrap();
    }

    #[test]
    fn olmayan_klasorde_turkce_hata_doner() {
        let g = Gecici::yeni("hata");
        let e = olustur(&g.0.join("yok").join("Ajan.lnk"), &g.0.join("a.exe"), &g.0, None).unwrap_err();
        assert!(e.contains("yazılamadı") && e.contains("0x"), "{e}");
    }

    #[test]
    fn bilinen_klasorler_bulunur() {
        assert!(masaustu().unwrap().is_absolute());
        assert!(programlar().unwrap().is_absolute());
    }

    /// `cargo test -p ajan --bin ajan kisayol_suresi -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn kisayol_suresi() {
        let g = Gecici::yeni("sure");
        for i in 0..3 {
            let t = std::time::Instant::now();
            olustur(&g.0.join(format!("Ajan{i}.lnk")), &std::env::current_exe().unwrap(), &g.0, Some("olcum")).unwrap();
            println!("yeni yontem {}: {:.2} ms", i + 1, t.elapsed().as_secs_f64() * 1000.0);
        }
    }
}
