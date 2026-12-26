//! Istemcinin baslattigi `ajan mcp` ile calisan komut cubugu arasindaki yol. Boylece model,
//! cubugun motorunu kullanir: kip, onay, nobetci ve durdurma tek yerde kalir.
//! Borular yalniz cubuk bir gorev yurutturken aciktir. Yon basina ayri boru: esanli acilmamis
//! tek boruda bekleyen okuma yazmayi kilitler.
#[cfg(windows)]
mod win {
use motor::Engine;
use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::io::FromRawHandle;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use windows::core::HSTRING;
use windows::Win32::Foundation::{ERROR_PIPE_CONNECTED, HANDLE};
use windows::Win32::Storage::FileSystem::{
    FILE_FLAGS_AND_ATTRIBUTES, FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_INBOUND, PIPE_ACCESS_OUTBOUND,
};
use windows::Win32::System::Pipes::{ConnectNamedPipe, CreateNamedPipeW, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT};

const AD: &str = "ajan-gorev";
pub const ORTAM: &str = "AJAN_KOPRU";
const YARIM_ISTEMCI: std::time::Duration = std::time::Duration::from_secs(2);

fn yol(ad: &str, yon: &str) -> String {
    format!(r"\\.\pipe\{ad}-{yon}")
}

fn boru(ad: &str, yon: &str, erisim: FILE_FLAGS_AND_ATTRIBUTES) -> io::Result<File> {
    let h = unsafe {
        CreateNamedPipeW(
            &HSTRING::from(yol(ad, yon)),
            erisim | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_TYPE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            1 << 16,
            1 << 16,
            0,
            None,
        )
    };
    if h.is_invalid() {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { File::from_raw_handle(h.0) })
}

fn bekle(f: &File) -> io::Result<()> {
    use std::os::windows::io::AsRawHandle;
    match unsafe { ConnectNamedPipe(HANDLE(f.as_raw_handle()), None) } {
        Ok(()) => Ok(()),
        Err(e) if e.code() == ERROR_PIPE_CONNECTED.to_hresult() => Ok(()),
        Err(e) => Err(e.into()),
    }
}

/// Istemci iki boru arasinda olurse `cevap` sonsuza dek beklenirdi: sure dolunca kendimiz baglanip
/// uyandiririz, `serve` de kapanmis istek borusunu gorup biter.
fn cevabi_bekle(ad: &str, cevap: &File) -> io::Result<()> {
    std::thread::scope(|s| {
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let doldu = Arc::new(AtomicBool::new(false));
        let d = doldu.clone();
        s.spawn(move || {
            if rx.recv_timeout(YARIM_ISTEMCI) == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
                d.store(true, Ordering::SeqCst);
                let _ = OpenOptions::new().read(true).open(yol(ad, "cevap"));
            }
        });
        let r = bekle(cevap);
        drop(tx);
        // Baglanan biz isek karsida istemci yok; `serve` bosuna beklemesin.
        if doldu.load(Ordering::SeqCst) { Err(io::ErrorKind::TimedOut.into()) } else { r }
    })
}

/// Acik kaldigi surece gelen istemcilere motoru sunar.
pub struct Kopru {
    ad: String,
    bitti: Arc<AtomicBool>,
    is: Option<std::thread::JoinHandle<()>>,
}
impl Kopru {
    pub fn ac(engine: Arc<Engine>) -> io::Result<Self> {
        Self::ac_adla(engine, AD)
    }

    pub fn ac_adla(engine: Arc<Engine>, ad: &str) -> io::Result<Self> {
        // Onceki gorevin istemcisi yeni kapaniyor olabilir.
        for _ in 0..20 {
            if let Ok(k) = Self::adla(engine.clone(), ad) {
                return Ok(k);
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        Self::adla(engine, ad)
    }

    fn adla(engine: Arc<Engine>, ad: &str) -> io::Result<Self> {
        let cift = {
            let ad = ad.to_string();
            move || Ok::<_, io::Error>((boru(&ad, "istek", PIPE_ACCESS_INBOUND)?, boru(&ad, "cevap", PIPE_ACCESS_OUTBOUND)?))
        };
        let mut ilk = Some(cift()?);
        let bitti = Arc::new(AtomicBool::new(false));
        let b = bitti.clone();
        let ad2 = ad.to_string();
        let is = std::thread::Builder::new().name("kopru".into()).spawn(move || {
            while let Some((istek, cevap)) = ilk.take().or_else(|| cift().ok()) {
                // Borulardan once kapanma istendiyse uyandiran da gelmeyecek.
                if b.load(Ordering::SeqCst) {
                    break;
                }
                let baglandi = bekle(&istek).and_then(|_| cevabi_bekle(&ad2, &cevap));
                if b.load(Ordering::SeqCst) {
                    break;
                }
                // Yarim kalan istemci kopruyu kapatmasin.
                if baglandi.is_err() {
                    drop((istek, cevap));
                    std::thread::sleep(std::time::Duration::from_millis(50));
                    continue;
                }
                let _ = motor::mcp::serve(engine.clone(), istek, cevap);
                if b.load(Ordering::SeqCst) {
                    break;
                }
            }
        })?;
        Ok(Kopru { ad: ad.into(), bitti, is: Some(is) })
    }
}
impl Drop for Kopru {
    fn drop(&mut self) {
        self.bitti.store(true, Ordering::SeqCst);
        // Baglanti bekleyen is parcacigini uyandirir. Istemci hala bagliysa onun kapanmasi beklenmez.
        let uyandi = baglan(&self.ad).is_some();
        if let Some(is) = self.is.take() {
            if uyandi || is.is_finished() {
                let _ = is.join();
            }
        }
    }
}

fn baglan(ad: &str) -> Option<(File, File)> {
    let istek = OpenOptions::new().write(true).open(yol(ad, "istek")).ok()?;
    let cevap = OpenOptions::new().read(true).open(yol(ad, "cevap")).ok()?;
    Some((istek, cevap))
}

/// Cubuk gorev yurutuyorsa stdin/stdout'u ona baglar ve bitince true doner.
pub fn aktar() -> bool {
    let ozel = std::env::var(ORTAM).ok().filter(|s| !s.trim().is_empty());
    let baglan = || baglan(ozel.as_deref().unwrap_or(AD));
    let Some((mut istek, mut cevap)) = baglan().or_else(|| {
        // Cubugun kendi alt sureci: bagimsiz sunucuya dusmesin, boru kisa sure dolu olabilir.
        ozel.as_ref()?;
        let b = (0..20).find_map(|_| {
            std::thread::sleep(std::time::Duration::from_millis(50));
            baglan()
        });
        b.or_else(|| {
            eprintln!("Ajan çubuğuna bağlanılamadı.");
            std::process::exit(1)
        })
    }) else {
        return false;
    };
    std::thread::spawn(move || {
        let _ = io::copy(&mut io::stdin().lock(), &mut istek);
    });
    let _ = io::copy(&mut cevap, &mut io::stdout().lock());
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn yarim_baglanan_istemci_kopruyu_kilitlemez() {
        let ad = format!("ajan-test-yarim-{}", std::process::id());
        let istek = boru(&ad, "istek", PIPE_ACCESS_INBOUND).unwrap();
        let cevap = boru(&ad, "cevap", PIPE_ACCESS_OUTBOUND).unwrap();
        drop(OpenOptions::new().write(true).open(yol(&ad, "istek")).unwrap());
        let _ = bekle(&istek);
        let bas = std::time::Instant::now();
        let _ = cevabi_bekle(&ad, &cevap);
        assert!(bas.elapsed() < YARIM_ISTEMCI * 3);
        let mut b = Vec::new();
        let _ = io::Read::read_to_end(&mut &istek, &mut b);
        assert!(b.is_empty());
    }

    #[test]
    fn tam_baglanan_istemci_beklemez() {
        let ad = format!("ajan-test-tam-{}", std::process::id());
        let istek = boru(&ad, "istek", PIPE_ACCESS_INBOUND).unwrap();
        let cevap = boru(&ad, "cevap", PIPE_ACCESS_OUTBOUND).unwrap();
        let istemci = baglan(&ad).unwrap();
        let bas = std::time::Instant::now();
        bekle(&istek).and_then(|_| cevabi_bekle(&ad, &cevap)).unwrap();
        assert!(bas.elapsed() < YARIM_ISTEMCI / 2);
        drop(istemci);
    }
}
}

#[cfg(windows)]
pub use win::{aktar, Kopru, ORTAM};

#[cfg(not(windows))]
mod unix {
    use motor::Engine;
    use std::io;
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};

    const AD: &str = "ajan-gorev";
    pub const ORTAM: &str = "AJAN_KOPRU";

    fn yol(ad: &str) -> PathBuf {
        std::env::temp_dir().join(format!("{ad}.sock"))
    }

    pub struct Kopru {
        yol: PathBuf,
        bitti: Arc<AtomicBool>,
        /// Bagli istemci: kapanirken kesilir, yoksa `serve` onun cikmasini bekler.
        bagli: Arc<Mutex<Option<UnixStream>>>,
        is: Option<std::thread::JoinHandle<()>>,
    }

    impl Kopru {
        pub fn ac(engine: Arc<Engine>) -> io::Result<Self> {
            Self::ac_adla(engine, AD)
        }

        pub fn ac_adla(engine: Arc<Engine>, ad: &str) -> io::Result<Self> {
            let p = yol(ad);
            let _ = std::fs::remove_file(&p);
            let listener = UnixListener::bind(&p)?;
            let bitti = Arc::new(AtomicBool::new(false));
            let b = bitti.clone();
            let bagli: Arc<Mutex<Option<UnixStream>>> = Arc::default();
            let bagli2 = bagli.clone();
            let is = std::thread::Builder::new().name("kopru".into()).spawn(move || {
                for conn in listener.incoming().flatten() {
                    *bagli2.lock().unwrap_or_else(|e| e.into_inner()) = conn.try_clone().ok();
                    if b.load(Ordering::SeqCst) {
                        break;
                    }
                    if let Ok(writer) = conn.try_clone() {
                        let _ = motor::mcp::serve(engine.clone(), conn, writer);
                    }
                    if b.load(Ordering::SeqCst) {
                        break;
                    }
                }
            })?;
            Ok(Kopru { yol: p, bitti, bagli, is: Some(is) })
        }
    }

    impl Drop for Kopru {
        fn drop(&mut self) {
            self.bitti.store(true, Ordering::SeqCst);
            if let Some(c) = self.bagli.lock().unwrap_or_else(|e| e.into_inner()).take() {
                let _ = c.shutdown(std::net::Shutdown::Both);
            }
            let _ = UnixStream::connect(&self.yol);
            let _ = std::fs::remove_file(&self.yol);
            if let Some(is) = self.is.take() {
                let _ = is.join();
            }
        }
    }

    pub fn aktar() -> bool {
        let ozel = std::env::var(ORTAM).ok().filter(|s| !s.trim().is_empty());
        let p = yol(ozel.as_deref().unwrap_or(AD));
        let Ok(mut tx) = UnixStream::connect(&p) else { return false };
        let Ok(mut rx) = tx.try_clone() else { return false };
        std::thread::spawn(move || {
            let _ = io::copy(&mut io::stdin().lock(), &mut tx);
        });
        let _ = io::copy(&mut rx, &mut io::stdout().lock());
        true
    }
}

#[cfg(not(windows))]
pub use unix::{aktar, Kopru, ORTAM};
