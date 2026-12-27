//! Cubugun dosya isleri: sohbetteki yolu acma karari ve ayar dosyasini kaybetmeden guncelleme.
use serde_json::{Map, Value};
use std::io::{ErrorKind, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

/// Cift tiklaninca kod calistirabilen ya da baska yere goturen turler (guvenlik'teki listeyi kapsar).
const PROGRAM: &[&str] = &[
    "exe", "com", "scr", "pif", "bat", "cmd", "ps1", "ps1xml", "ps2", "psc1", "psc2", "psm1", "psd1", "vbs", "vbe", "js",
    "jse", "ws", "wsf", "wsh", "wsc", "sct", "hta", "msi", "msp", "mst", "msix", "msixbundle", "appx", "appxbundle",
    "appinstaller", "application", "appref-ms", "reg", "inf", "lnk", "url", "website", "cpl", "msc", "jar", "jnlp", "iso",
    "img", "vhd", "vhdx", "py", "pyw", "pyc", "pyz", "pyzw", "rb", "rbw", "pl", "sh", "bash", "chm", "hlp", "gadget",
    "scf", "library-ms", "search-ms", "searchconnector-ms", "settingcontent-ms", "diagcab", "diagpkg", "theme",
    "themepack", "deskthemepack", "rdp", "xll", "wll", "ppa", "ppam", "ade", "adp", "mde", "accde", "ahk", "au3", "vsto",
    "vsix", "mht", "mhtml",
];

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Acma {
    Ac(PathBuf),
    /// Calistirilabilir: Gezgin'de yalniz secili gosterilir.
    Goster(PathBuf),
}

/// `C:\...` disindaki her sey (ag, aygit, goreli, `dosya:akis`) dosya sistemine dokunulmadan elenir.
pub(crate) fn yerel_yol(yol: &str) -> Option<PathBuf> {
    let y = yol.trim().replace('/', "\\");
    let kalan = match y.as_bytes() {
        [h, b':', b'\\', ..] if h.is_ascii_alphabetic() => &y[2..],
        _ => return None,
    };
    if kalan.contains([':', '"', '<', '>', '|', '*', '?']) || kalan.contains(char::is_control) {
        return None;
    }
    // `a.exe\.`, `a.exe\b\..` ve sondaki nokta/bosluk Windows'un gorecegi bicime iner.
    std::path::absolute(y).ok()
}

fn program_mu(p: &Path) -> bool {
    let ad = p.file_name().map(|a| a.to_string_lossy().to_lowercase()).unwrap_or_default();
    ad.trim_end_matches(['.', ' ']).rsplit_once('.').is_some_and(|(_, u)| PROGRAM.contains(&u))
}

pub(crate) fn acma(yol: &str) -> Option<Acma> {
    let p = yerel_yol(yol)?;
    let bilgi = std::fs::metadata(&p).ok()?;
    if bilgi.is_dir() {
        return Some(Acma::Ac(p));
    }
    // Kisa ad (`KOTU~1.EXE`) ve baglanti asil dosyanin turunu gizlemesin; cozulemezse acilmaz.
    let guvenli = !program_mu(&p) && std::fs::canonicalize(&p).is_ok_and(|a| !program_mu(&a));
    Some(if guvenli { Acma::Ac(p) } else { Acma::Goster(p) })
}

pub(crate) fn gezgin(a: &Acma) -> Command {
    let mut c = Command::new("explorer.exe");
    match a {
        // Gezgin virgulu ayirici sayar: tirnaksiz `kotu.exe,x.pdf` programi acardi.
        Acma::Ac(p) if p.to_string_lossy().contains(',') => {
            c.raw_arg(format!("\"{}\"", p.to_string_lossy().trim_end_matches('\\')))
        }
        Acma::Ac(p) => c.arg(p),
        Acma::Goster(p) => c.raw_arg(format!("/select,\"{}\"", p.display())),
    };
    c
}

/// Dosya yoksa bos nesne; varsa ama okunamiyor ya da nesne degilse `Err`.
pub(crate) fn ayar_oku(yol: &Path) -> Result<Map<String, Value>, String> {
    let metin = match std::fs::read_to_string(yol) {
        Ok(m) => m,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Map::new()),
        Err(e) => return Err(format!("dosya okunamadı ({e})")),
    };
    match serde_json::from_str(metin.trim_start_matches('\u{feff}')) {
        Ok(Value::Object(o)) => Ok(o),
        Ok(_) => Err("dosya bozuk".into()),
        Err(e) => Err(format!("dosya bozuk, satır {}", e.line())),
    }
}

/// Ayarlar sayfasinin gosterdigi alanlar. Anahtarlar model metni de gosteren sayfaya verilmez.
const SAYFADAKI: &[&str] = &[
    "saglayici", "claude_hizli", "claude_guclu", "claude_acik_tut", "ollama_on_yukle", "ollama_sicak", "ollama_dinamik", "sohbet_modu", "ekrana_gore", "gorunum", "ada_hap",
    "cam_kenar", "yuz", "imlec_hizi", "konusurken_ac", "ham_mikrofon", "uyandirma", "ollama_model", "onaysiz_calis",
];
pub(crate) fn sayfaya(mut ayar: Map<String, Value>) -> Map<String, Value> {
    ayar.retain(|k, _| SAYFADAKI.contains(&k.as_str()));
    ayar
}

/// Kayit, sormadan calismayi yeni mi aciyor? Bunu yalniz kullanicinin kendi basisi yapabilir.
pub(crate) fn sormayi_kapatir(yol: &Path, yama: &Map<String, Value>) -> bool {
    let acik = |m: &Map<String, Value>| m.get("onaysiz_calis").and_then(Value::as_bool) == Some(true);
    acik(yama) && !ayar_oku(yol).is_ok_and(|o| acik(&o))
}

/// Izin cevabi ve sesli ayar da ayni dosyayi degistirir; `ajan` tarafiyla ayni kilit dosyasi tutulur.
/// Arayuz parcacigi donmasin diye sinirli beklenir.
fn kilitle(yol: &Path) -> Result<std::fs::File, String> {
    const EN_COK: Duration = Duration::from_millis(500);
    let hata = |e: std::io::Error| format!("dosya kilitlenemedi ({e})");
    if let Some(d) = yol.parent() {
        std::fs::create_dir_all(d).map_err(hata)?;
    }
    let f = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(yol.with_extension("json.kilit")).map_err(hata)?;
    let bas = Instant::now();
    while f.try_lock().is_err() {
        if bas.elapsed() > EN_COK {
            return Err("dosya şu an kullanılıyor, yeniden dene".into());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    Ok(f)
}

/// Yalniz verilen alanlari degistirir. Yarida kalan yazma eski dosyayi bozmaz.
pub(crate) fn ayar_kaydet(yol: &Path, yama: &Map<String, Value>) -> Result<(), String> {
    let _kilit = kilitle(yol)?;
    let mut o = ayar_oku(yol)?;
    o.extend(yama.iter().map(|(k, v)| (k.clone(), v.clone())));
    let metin = serde_json::to_string_pretty(&Value::Object(o)).map_err(|e| e.to_string())?;
    let gecici = yol.with_extension(format!("json.{}.tmp", std::process::id()));
    let yaz = || {
        if let Some(d) = yol.parent() {
            std::fs::create_dir_all(d)?;
        }
        let mut f = std::fs::File::create(&gecici)?;
        f.write_all(metin.as_bytes())?;
        f.sync_all()?;
        drop(f);
        // Virus tarayici ya da okuyan baska surec dosyayi bir an tutabilir.
        for _ in 0..10 {
            if std::fs::rename(&gecici, yol).is_ok() {
                return Ok(());
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        std::fs::rename(&gecici, yol)
    };
    yaz().map_err(|e: std::io::Error| {
        let _ = std::fs::remove_file(&gecici);
        format!("dosya yazılamadı ({e})")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    struct Klasor(PathBuf);
    impl Klasor {
        fn yeni(ad: &str) -> Self {
            let k = std::env::temp_dir().join(format!("ajan-arayuz-{ad}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&k);
            std::fs::create_dir_all(&k).unwrap();
            Klasor(k)
        }
        fn dosya(&self, ad: &str) -> PathBuf {
            let p = self.0.join(ad);
            std::fs::write(&p, "x").unwrap();
            p
        }
    }
    impl Drop for Klasor {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn ag_aygit_ve_goreli_yol_elenir() {
        for y in [
            "\\\\sunucu\\pay\\a.txt", "//sunucu/pay/a.txt", "\\/sunucu\\pay", "\\\\?\\C:\\a.txt", "\\\\?\\UNC\\s\\p", "\\\\.\\pipe\\x",
            "\\??\\C:\\a", "file://s/p", "a.txt", "C:a.txt", "\\a.txt", "C:\\a.txt:gizli", "C:\\a\" /e,\"C:\\b", "",
        ] {
            assert_eq!(yerel_yol(y), None, "{y}");
            assert_eq!(acma(y), None, "{y}");
        }
        assert_eq!(yerel_yol("C:/a b/ş.txt"), Some("C:\\a b\\ş.txt".into()));
    }

    #[test]
    fn program_acilmaz_belge_acilir() {
        let k = Klasor::yeni("ac");
        let metin = |p: &Path| p.to_str().unwrap().to_string();
        for ad in ["a.exe", "a.PDF.Js", "a.lnk", "a.bat", "a.ps1", "a.url", "a.hta", "a.msi", "a.py"] {
            let p = k.dosya(ad);
            assert_eq!(acma(&metin(&p)), Some(Acma::Goster(p)), "{ad}");
        }
        // Windows'un ayni dosyaya indirdigi yazimlar da calistirmaz.
        for ek in [".", " .", "\\.", "\\b\\.."] {
            let y = format!("{}{ek}", metin(&k.0.join("a.exe")));
            assert!(!matches!(acma(&y), Some(Acma::Ac(_))), "{y}");
        }
        for ad in ["a.pdf", "a.txt", "a.docx", "adsiz", "ş ç.png"] {
            let p = k.dosya(ad);
            assert_eq!(acma(&metin(&p)), Some(Acma::Ac(p)), "{ad}");
        }
        std::fs::create_dir_all(k.0.join("proje.exe")).unwrap();
        assert_eq!(acma(&metin(&k.0)), Some(Acma::Ac(k.0.clone())));
        assert!(matches!(acma(&metin(&k.0.join("proje.exe"))), Some(Acma::Ac(_))));
        assert_eq!(acma(&metin(&k.0.join("yok.pdf"))), None);
    }

    #[test]
    fn gezgin_satiri() {
        let satir = |a| format!("{:?}", gezgin(&a));
        assert!(satir(Acma::Goster("C:\\a b\\x,y.exe".into())).ends_with("/select,\"C:\\a b\\x,y.exe\""));
        assert!(satir(Acma::Ac("C:\\t\\kotu.exe,b.pdf".into())).ends_with(" \"C:\\t\\kotu.exe,b.pdf\""));
    }

    #[test]
    fn bozuk_ayar_dosyasi_ezilmez() {
        let k = Klasor::yeni("bozuk");
        let p = k.0.join("ayarlar.json");
        let yama = json!({"uyandirma": null, "saglayici": "ollama"});
        let yama = yama.as_object().unwrap();
        for ham in [&b"{\"gemini_api_anahtar\": \"x\",}"[..], b"[1]", b"", b"{\"a\":\"\xff\"}"] {
            std::fs::write(&p, ham).unwrap();
            assert!(ayar_kaydet(&p, yama).is_err());
            assert_eq!(std::fs::read(&p).unwrap(), ham);
        }
        // Dosyanin yerinde klasor: okunamaz, yazilmaz.
        assert!(ayar_kaydet(&k.0, yama).is_err() && k.0.is_dir());
    }

    #[test]
    fn ayar_kaydi_oteki_alanlari_korur() {
        let k = Klasor::yeni("ayar");
        let p = k.0.join("Ajan").join("ayarlar.json");
        let yama = json!({"saglayici": "ollama"});
        let yama = yama.as_object().unwrap();
        ayar_kaydet(&p, yama).unwrap();
        std::fs::write(&p, "\u{feff}{\"saglayici\":\"claude\",\"gemini_api_anahtar\":\"x\"}").unwrap();
        ayar_kaydet(&p, yama).unwrap();
        assert_eq!(Value::Object(ayar_oku(&p).unwrap()), json!({"saglayici":"ollama","gemini_api_anahtar":"x"}));
        let kalan = || std::fs::read_dir(p.parent().unwrap()).unwrap().flatten().filter(|g| g.path().extension().is_some_and(|u| u == "tmp")).count();
        assert_eq!(kalan(), 0, "geçici dosya kaldı");
        // Yazma basarisizsa hata doner ve eski dosya durur.
        let mut izin = std::fs::metadata(&p).unwrap().permissions();
        izin.set_readonly(true);
        std::fs::set_permissions(&p, izin.clone()).unwrap();
        let sonuc = ayar_kaydet(&p, json!({"saglayici":"api"}).as_object().unwrap());
        assert_eq!(sonuc.is_err(), ayar_oku(&p).unwrap()["saglayici"] == "ollama");
        #[allow(clippy::permissions_set_readonly_false)]
        izin.set_readonly(false);
        let _ = std::fs::set_permissions(&p, izin);
        assert_eq!(kalan(), 0);
    }

    #[test]
    fn sayfa_anahtari_gormez_ve_sormayi_gizlice_kapatamaz() {
        let o = |v: Value| v.as_object().unwrap().clone();
        let s = sayfaya(o(json!({"saglayici": "api", "api_anahtar": "x", "gemini_api_anahtar": "y", "onaysiz_calis": true})));
        assert_eq!(Value::Object(s), json!({"saglayici": "api", "onaysiz_calis": true}));
        // Sayfanin okudugu her alan listede.
        let sayfa = include_str!("sayfa.html").replace("\r\n", "\n");
        let islev = sayfa.split("window.ajanSettings = ").nth(1).and_then(|k| k.split("\n};\n").next()).unwrap();
        for ad in islev.split("a.").skip(1).filter_map(|k| k.split(|c: char| !c.is_ascii_alphanumeric() && c != '_').next()) {
            assert!(SAYFADAKI.contains(&ad), "{ad}");
        }
        let k = Klasor::yeni("sormadan");
        let p = k.0.join("ayarlar.json");
        let (ac, kapa) = (o(json!({"onaysiz_calis": true})), o(json!({"onaysiz_calis": false})));
        assert!(sormayi_kapatir(&p, &ac) && !sormayi_kapatir(&p, &kapa));
        std::fs::write(&p, r#"{"onaysiz_calis":true}"#).unwrap();
        assert!(!sormayi_kapatir(&p, &ac), "zaten acik: oteki ayarlar kaydedilir");
    }

    #[test]
    fn es_zamanli_ayar_kaydi_kaybolmaz() {
        let k = Klasor::yeni("kilit");
        let p = k.0.join("ayarlar.json");
        // `ajan::dosya::kilitle` bu adi kullanir.
        let oteki = std::fs::File::create(k.0.join("ayarlar.json.kilit")).unwrap();
        oteki.lock().unwrap();
        std::thread::scope(|s| {
            let is = s.spawn(|| ayar_kaydet(&p, json!({"saglayici": "ollama"}).as_object().unwrap()));
            std::thread::sleep(Duration::from_millis(80));
            std::fs::write(&p, r#"{"onaysiz_calis":true}"#).unwrap();
            oteki.unlock().unwrap();
            is.join().unwrap().unwrap();
        });
        assert_eq!(Value::Object(ayar_oku(&p).unwrap()), json!({"onaysiz_calis": true, "saglayici": "ollama"}));
        // Birakilmayan kilit arayuzu dondurmaz, hicbir sey yazilmaz.
        oteki.lock().unwrap();
        assert!(ayar_kaydet(&p, json!({"saglayici": "api"}).as_object().unwrap()).is_err());
        assert_eq!(ayar_oku(&p).unwrap()["saglayici"], "ollama");
    }
}
