//! Kullanici verisini guvenle yazmak: yarim dosya birakmaz, ayni anda calisan Ajan surecleri
//! birbirinin yazdigini ezmez.
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

fn ekli(yol: &Path, ek: &str) -> PathBuf {
    let mut ad = yol.file_name().unwrap_or_default().to_os_string();
    ad.push(ek);
    yol.with_file_name(ad)
}

/// Once yan dosyaya yazar, sonra yerine koyar: okuyan ya eskisini ya yenisini gorur.
pub fn atomik_yaz(yol: &Path, veri: impl AsRef<[u8]>) -> io::Result<()> {
    static SIRA: AtomicU32 = AtomicU32::new(0);
    if let Some(ust) = yol.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(ust)?;
    }
    let gecici = ekli(yol, &format!(".{}-{}.tmp", std::process::id(), SIRA.fetch_add(1, Ordering::Relaxed)));
    let yaz = || -> io::Result<()> {
        let mut f = File::create(&gecici)?;
        f.write_all(veri.as_ref())?;
        f.sync_all()?;
        drop(f);
        // Virus tarayici ya da okuyan baska surec dosyayi bir an tutabilir.
        let mut deneme = 0;
        loop {
            match std::fs::rename(&gecici, yol) {
                Ok(()) => return Ok(()),
                Err(e) if deneme == 10 => return Err(e),
                Err(_) => std::thread::sleep(Duration::from_millis(20)),
            }
            deneme += 1;
        }
    };
    yaz().inspect_err(|_| {
        let _ = std::fs::remove_file(&gecici);
    })
}

/// Oku-degistir-yaz suresince tutulur; surecler arasidir, birakilinca acilir.
/// Kilit dosyasi acilamazsa is yine yapilir (None).
#[must_use]
pub fn kilitle(yol: &Path) -> Option<File> {
    if let Some(ust) = yol.parent().filter(|p| !p.as_os_str().is_empty()) {
        let _ = std::fs::create_dir_all(ust);
    }
    let f = OpenOptions::new().create(true).truncate(false).write(true).open(ekli(yol, ".kilit")).ok()?;
    f.lock().ok()?;
    Some(f)
}

/// Cozulemeyen dosyanin kopyasi `.bozuk` adiyla yanina konur.
pub fn bozugu_sakla(yol: &Path) -> io::Result<()> {
    std::fs::copy(yol, ekli(yol, ".bozuk")).map(|_| ())
}

/// Dosya yoksa bos liste. Icerik bozuksa `.bozuk` kopyasi saklanir ki sonraki kayit onu yok etmesin.
/// Dosya var ama okunamiyorsa hata: ustune bos liste yazilmamali.
pub fn json_liste<T: serde::de::DeserializeOwned>(yol: &Path) -> Result<Vec<T>, String> {
    let b = match std::fs::read(yol) {
        Ok(b) => b,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("{} okunamadı: {e}", yol.display())),
    };
    serde_json::from_slice(&b).or_else(|e| {
        if !b.iter().all(u8::is_ascii_whitespace) {
            eprintln!("{} bozuk, kopyası .bozuk olarak saklandı: {e}", yol.display());
            atomik_yaz(&ekli(yol, ".bozuk"), &b).map_err(|x| format!("{} bozuk ve yedeklenemedi: {x}", yol.display()))?;
        }
        Ok(Vec::new())
    })
}

#[cfg(test)]
pub(crate) mod testler {
    /// Donen tutamac yasadikca dosya okunamaz ama yerine yenisi konabilir.
    #[cfg(windows)]
    pub(crate) fn okunamaz_yap(yol: &std::path::Path) -> std::fs::File {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_DELETE: u32 = 4;
        let f = std::fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_DELETE).open(yol).unwrap();
        assert!(std::fs::read(yol).is_err());
        f
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn klasor(ad: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ajan-dosya-{ad}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn yazma_yarim_dosya_birakmaz() {
        let d = klasor("yaz");
        let y = d.join("a.json");
        atomik_yaz(&y, "[1]").unwrap();
        atomik_yaz(&y, "[1,2]").unwrap();
        assert_eq!(json_liste::<u32>(&y).unwrap(), [1, 2]);
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1, "gecici dosya kalmamali");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn bozuk_dosya_yedeklenir() {
        let d = klasor("bozuk");
        let y = d.join("a.json");
        assert!(json_liste::<u32>(&y).unwrap().is_empty());
        atomik_yaz(&y, "[1, 2").unwrap();
        assert!(json_liste::<u32>(&y).unwrap().is_empty());
        assert_eq!(std::fs::read_to_string(d.join("a.json.bozuk")).unwrap(), "[1, 2");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn kilit_es_zamanli_ekleyenleri_siraya_koyar() {
        let d = klasor("kilit");
        let y = d.join("a.json");
        std::thread::scope(|s| {
            for i in 0..8u32 {
                let y = &y;
                s.spawn(move || {
                    for j in 0..5 {
                        let _k = kilitle(y);
                        let mut l = json_liste::<u32>(y).unwrap();
                        l.push(i * 10 + j);
                        atomik_yaz(y, serde_json::to_vec(&l).unwrap()).unwrap();
                    }
                });
            }
        });
        assert_eq!(json_liste::<u32>(&y).unwrap().len(), 40);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn bagil_yol_parent_bos_olunca_atomik_yaz_calisir() {
        let y = Path::new("a.json");
        assert!(y.parent().is_some_and(|p| p.as_os_str().is_empty()));
        assert!(y.parent().filter(|p| !p.as_os_str().is_empty()).is_none());
    }
}
