//! Windows acilisinda sessiz otomatik baslatma (`/baslangic`, `/baslangic ac`, `/baslangic kapat`).
//! `%APPDATA%\Microsoft\Windows\Start Menu\Programs\Startup\Ajan.lnk` kisayolunu
//! `IShellLinkW` ile (`kisayol.rs`) yonetir.

use std::path::{Path, PathBuf};

const KISAYOL_ADI: &str = "Ajan.lnk";

#[cfg(target_os = "macos")]
fn plist_yolu() -> Result<PathBuf, String> {
    let home = std::env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .ok_or_else(|| "HOME ortam değişkeni bulunamadı.".to_string())?;
    Ok(PathBuf::from(home).join("Library").join("LaunchAgents").join("com.ajan.agent.plist"))
}

/// Kullanicinin Windows Startup klasorundeki `Ajan.lnk` yolunu olusturur.
#[cfg_attr(not(windows), allow(dead_code))]
fn kisayol_yolu_kokten(appdata: &Path) -> PathBuf {
    appdata
        .join("Microsoft")
        .join("Windows")
        .join("Start Menu")
        .join("Programs")
        .join("Startup")
        .join(KISAYOL_ADI)
}

/// `%APPDATA%` ortam degiskeninden `Ajan.lnk` kisayol yolunu cozer.
#[cfg(windows)]
fn kisayol_yolu() -> Result<PathBuf, String> {
    let appdata = std::env::var_os("APPDATA")
        .filter(|v| !v.is_empty())
        .ok_or_else(|| "APPDATA ortam değişkeni bulunamadı.".to_string())?;
    Ok(kisayol_yolu_kokten(Path::new(&appdata)))
}

#[cfg(not(windows))]
fn kisayol_yolu() -> Result<PathBuf, String> {
    #[cfg(target_os = "macos")]
    {
        plist_yolu()
    }
    #[cfg(not(target_os = "macos"))]
    {
        Err("Bu platformda otomatik başlatma desteklenmiyor.".into())
    }
}

/// Kisayol dursa da Gorev Yoneticisi'nden kapatildiysa Windows onu baslatmaz.
#[cfg(windows)]
fn gorev_yoneticisinde_kapali() -> bool {
    crate::bakim::olcum::kapali(windows::Win32::System::Registry::HKEY_CURRENT_USER, "StartupFolder", KISAYOL_ADI)
}
#[cfg(not(windows))]
fn gorev_yoneticisinde_kapali() -> bool {
    false
}

/// Otomatik baslatmanin acik olup olmadigini doner.
#[allow(dead_code)]
pub fn acik_mi() -> bool {
    kisayol_yolu().map(|p| p.is_file()).unwrap_or(false) && !gorev_yoneticisinde_kapali()
}

/// Otomatik baslatmayi acar (Windows: Startup `.lnk`, macOS: LaunchAgent `.plist`).
pub fn ac() -> Result<String, String> {
    #[cfg(windows)]
    {
        let kisayol = kisayol_yolu()?;
        if let Some(ust) = kisayol.parent() {
            std::fs::create_dir_all(ust)
                .map_err(|e| format!("Başlangıç klasörü hazırlanamadı: {e}"))?;
        }

        let exe = std::env::current_exe()
            .map_err(|e| format!("Çalışan Ajan konumu alınamadı: {e}"))?;
        let calisma_dizini = exe
            .parent()
            .ok_or_else(|| "Ajan çalışma dizini belirlenemedi.".to_string())?;

        crate::kisayol::olustur(&kisayol, &exe, calisma_dizini, Some("Ajan - Windows baslangic kisayolu"))
            .map_err(|e| format!("Başlangıç kısayolu oluşturulamadı: {e}"))?;
        if gorev_yoneticisinde_kapali() {
            use windows::core::w;
            use windows::Win32::System::Registry::{RegDeleteKeyValueW, HKEY_CURRENT_USER};
            let r = unsafe {
                RegDeleteKeyValueW(
                    HKEY_CURRENT_USER,
                    w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\StartupFolder"),
                    w!("Ajan.lnk"),
                )
            };
            if r.is_err() {
                return Err("Kısayol kondu ama Ajan, Görev Yöneticisi > Başlangıç uygulamaları'nda kapalı; oradan etkinleştir.".into());
            }
        }

        Ok(format!(
            "Windows başlangıçta otomatik başlatma açıldı.\nKısayol: `{}`",
            kisayol.display()
        ))
    }
    #[cfg(target_os = "macos")]
    {
        let plist = plist_yolu()?;
        if let Some(ust) = plist.parent() {
            std::fs::create_dir_all(ust)
                .map_err(|e| format!("LaunchAgents klasörü hazırlanamadı: {e}"))?;
        }
        let exe = std::env::current_exe()
            .map_err(|e| format!("Çalışan Ajan konumu alınamadı: {e}"))?;
        let exe_s = exe.display().to_string().replace('&', "&amp;").replace('<', "&lt;");
        let icerik = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
             <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
             <plist version=\"1.0\"><dict>\n\
             <key>Label</key><string>com.ajan.agent</string>\n\
             <key>ProgramArguments</key><array><string>{exe_s}</string></array>\n\
             <key>RunAtLoad</key><true/>\n\
             </dict></plist>\n"
        );
        std::fs::write(&plist, icerik).map_err(|e| format!("LaunchAgent yazılamadı: {e}"))?;
        Ok(format!("macOS otomatik başlatma açıldı.\nDosya: `{}`", plist.display()))
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        Err("Bu platformda otomatik başlatma desteklenmiyor.".into())
    }
}

/// Otomatik baslatmayi kapatir.
pub fn kapat() -> Result<String, String> {
    let kisayol = kisayol_yolu()?;
    if !kisayol.exists() {
        return Ok("Başlangıçta otomatik başlatma zaten kapalı.".into());
    }
    std::fs::remove_file(&kisayol)
        .map_err(|e| format!("Başlangıç dosyası silinemedi: {e}"))?;
    Ok("Başlangıçta otomatik başlatma kapatıldı.".into())
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Komut {
    Durum,
    Ac,
    Kapat,
    Bilinmeyen(String),
}

fn turkce_sade(metin: &str) -> String {
    metin
        .trim()
        .chars()
        .map(|c| match c {
            'İ' | 'I' | 'ı' => 'i',
            'Ş' | 'ş' => 's',
            'Ğ' | 'ğ' => 'g',
            'Ü' | 'ü' => 'u',
            'Ö' | 'ö' => 'o',
            'Ç' | 'ç' => 'c',
            _ => c.to_ascii_lowercase(),
        })
        .collect()
}

fn komut_coz(arg: &str) -> Komut {
    let sade = turkce_sade(arg);
    let alt = sade
        .strip_prefix("/baslangic")
        .or_else(|| sade.strip_prefix("baslangic"))
        .unwrap_or(&sade)
        .trim();

    match alt {
        "" | "durum" => Komut::Durum,
        "ac" | "etkin" | "on" | "1" => Komut::Ac,
        "kapat" | "devre disi" | "off" | "0" => Komut::Kapat,
        diger => Komut::Bilinmeyen(diger.to_string()),
    }
}

fn durum_metni(acik: bool, yol: Option<&Path>) -> String {
    if acik {
        match yol {
            Some(p) => format!(
                "Windows başlangıçta otomatik başlatma: **Açık**\nKısayol: `{}`\nKapatmak için `/baslangic kapat` yaz.",
                p.display()
            ),
            None => "Windows başlangıçta otomatik başlatma: **Açık**\nKapatmak için `/baslangic kapat` yaz.".into(),
        }
    } else {
        "Windows başlangıçta otomatik başlatma: **Kapalı**\nAçmak için `/baslangic ac` yaz.".into()
    }
}

/// `/baslangic`, `/baslangic ac` ve `/baslangic kapat` komutlarini isler.
/// Hem yalniz alt argumani (`""`, `"ac"`, `"kapat"`) hem de tam komutu (`"/baslangic ac"`) kabul eder.
pub fn komut_isle(arg: &str) -> String {
    match komut_coz(arg) {
        Komut::Durum => {
            let yol = kisayol_yolu().ok();
            let acik = yol.as_deref().map(Path::is_file).unwrap_or(false) && !gorev_yoneticisinde_kapali();
            durum_metni(acik, yol.as_deref())
        }
        Komut::Ac => match ac() {
            Ok(msj) | Err(msj) => msj,
        },
        Komut::Kapat => match kapat() {
            Ok(msj) | Err(msj) => msj,
        },
        Komut::Bilinmeyen(gecersiz) => format!(
            "Bilinmeyen başlangıç komutu: `{gecersiz}`.\nKullanım: `/baslangic`, `/baslangic ac`, `/baslangic kapat`"
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_kisayol_yolu_dogru_kurulur() {
        let appdata = Path::new(r"C:\Users\Kullanici\AppData\Roaming");
        let yol = kisayol_yolu_kokten(appdata);
        let parcalar: Vec<&str> = yol
            .iter()
            .filter_map(|p| p.to_str())
            .collect();
        let son_alti = &parcalar[parcalar.len() - 6..];
        assert_eq!(
            son_alti,
            &[
                "Microsoft",
                "Windows",
                "Start Menu",
                "Programs",
                "Startup",
                "Ajan.lnk"
            ]
        );
    }

    #[test]
    fn komut_cozucu_tum_bicimleri_anlar() {
        assert_eq!(komut_coz(""), Komut::Durum);
        assert_eq!(komut_coz("   "), Komut::Durum);
        assert_eq!(komut_coz("/baslangic"), Komut::Durum);
        assert_eq!(komut_coz("/başlangıç"), Komut::Durum);
        assert_eq!(komut_coz("/baslangic durum"), Komut::Durum);

        assert_eq!(komut_coz("ac"), Komut::Ac);
        assert_eq!(komut_coz("aç"), Komut::Ac);
        assert_eq!(komut_coz("/baslangic ac"), Komut::Ac);
        assert_eq!(komut_coz("/başlangıç AÇ"), Komut::Ac);

        assert_eq!(komut_coz("kapat"), Komut::Kapat);
        assert_eq!(komut_coz("/baslangic kapat"), Komut::Kapat);
        assert_eq!(komut_coz("  /BASLANGIC   KAPAT  "), Komut::Kapat);

        assert_eq!(komut_coz("/baslangic foo"), Komut::Bilinmeyen("foo".into()));
    }

    #[test]
    fn durum_metni_acik_ve_kapali_icin_anlamli() {
        let yol = Path::new(r"C:\Startup\Ajan.lnk");
        let acik = durum_metni(true, Some(yol));
        assert!(acik.contains("Açık"));
        assert!(acik.contains("Ajan.lnk"));
        assert!(acik.contains("/baslangic kapat"));

        let kapali = durum_metni(false, None);
        assert!(kapali.contains("Kapalı"));
        assert!(kapali.contains("/baslangic ac"));
    }
}
