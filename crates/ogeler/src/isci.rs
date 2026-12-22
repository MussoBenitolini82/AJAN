//! Sureli calistirma. Her cagri bosta bir isciyi alir; sure dolarsa isci terk edilir, yerine
//! yenisi acilir. Kuyruk yoktur: takilan bir uygulama baska cagriyi bekletemez.
use ortak::{Error, Result};
use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, sync_channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Ayni anda yasayabilecek isci (terk edilip hala takili olanlar dahil).
const EN_COK: usize = 12;
/// Iscinin acilisi (COM, UIA) isin suresinden sayilmaz; en cok bu kadar beklenir.
const ACILIS: Duration = Duration::from_secs(4);

/// Geri alinamaz adim ile cagiranin vazgecmesi arasindaki yarisi tek karara indirir.
#[derive(Clone, Default)]
pub struct Iptal(Arc<AtomicU8>);
impl Iptal {
    /// Eylemden hemen once: cagiran vazgectiyse eylem yapilmaz.
    pub fn basla(&self) -> Result<()> {
        self.0.compare_exchange(0, 1, Ordering::SeqCst, Ordering::SeqCst).map(|_| ()).map_err(|_| Error::Timeout)
    }
    fn vazgec(&self) {
        let _ = self.0.compare_exchange(0, 2, Ordering::SeqCst, Ordering::SeqCst);
    }
}

type Is<C> = Box<dyn FnOnce(std::result::Result<&mut C, Error>) + Send>;

pub struct Havuz<C> {
    kur: fn() -> Result<C>,
    bos: Mutex<Vec<Sender<Is<C>>>>,
    canli: Arc<AtomicUsize>,
}

struct Sayac(Arc<AtomicUsize>);
impl Drop for Sayac {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl<C: 'static> Havuz<C> {
    /// `kur` her isci is parcaciginda bir kez calisir.
    pub fn new(kur: fn() -> Result<C>) -> Self {
        Self { kur, bos: Mutex::default(), canli: Arc::default() }
    }

    fn yeni_isci(&self) -> Result<Sender<Is<C>>> {
        let onceki = self.canli.fetch_add(1, Ordering::SeqCst);
        let sayac = Sayac(self.canli.clone());
        if onceki >= EN_COK {
            return Err(Error::Os("yanit vermeyen uygulamalar yuzunden isci kalmadi".into()));
        }
        let (tx, rx) = channel::<Is<C>>();
        let (hazir_tx, hazir_rx) = sync_channel::<()>(1);
        let kur = self.kur;
        std::thread::Builder::new()
            .name("ogeler-isci".into())
            .spawn(move || {
                let _sayac = sayac;
                let c = kur();
                let _ = hazir_tx.send(());
                match c {
                    Ok(mut c) => {
                        while let Ok(is) = rx.recv() {
                            is(Ok(&mut c));
                        }
                    }
                    Err(e) => {
                        if let Ok(is) = rx.recv() {
                            // Kuyruk cevaptan once kapanir: cagiran bu isciyi yeniden kullanmaya kalkarsa isi geri gelir.
                            drop(rx);
                            is(Err(e));
                        }
                    }
                }
            })
            .map_err(|e| Error::Os(e.to_string()))?;
        let _ = hazir_rx.recv_timeout(ACILIS);
        Ok(tx)
    }

    pub fn calistir<T: Send + 'static>(
        &self,
        sure: Duration,
        f: impl FnOnce(&mut C, &Iptal) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let iptal = Iptal::default();
        let (tx, rx) = sync_channel(1);
        let ip = iptal.clone();
        let mut is: Is<C> = Box::new(move |c| {
            let _ = tx.send(c.and_then(|c| f(c, &ip)));
        });
        // Olmus (panik) isci bosta gorunebilir: is geri gelir, siradaki denenir.
        let isci = loop {
            let aday = self.bos.lock().unwrap_or_else(|e| e.into_inner()).pop();
            let yeni = aday.is_none();
            let isci = match aday {
                Some(i) => i,
                None => self.yeni_isci()?,
            };
            match isci.send(is) {
                Ok(()) => break isci,
                Err(_) if yeni => return Err(Error::Os("isci baslamadi".into())),
                Err(geri) => is = geri.0,
            }
        };
        match rx.recv_timeout(sure) {
            Ok(sonuc) => {
                self.bos.lock().unwrap_or_else(|e| e.into_inner()).push(isci);
                sonuc
            }
            Err(RecvTimeoutError::Timeout) => {
                iptal.vazgec();
                Err(Error::Timeout)
            }
            Err(RecvTimeoutError::Disconnected) => Err(Error::Os("isci beklenmedik bicimde kapandi".into())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;
    use std::time::Instant;

    const SN: Duration = Duration::from_secs(1);

    fn uyu(ms: u64) {
        std::thread::sleep(Duration::from_millis(ms));
    }
    fn say(c: &mut u32, _: &Iptal) -> Result<u32> {
        *c += 1;
        Ok(*c)
    }

    #[test]
    fn takilan_isci_digerini_bekletmez() {
        let h = Havuz::new(|| Ok(0u32));
        let t = Instant::now();
        let r = h.calistir(Duration::from_millis(50), |_, _| {
            uyu(1500);
            Ok(())
        });
        assert_eq!(r, Err(Error::Timeout));
        assert_eq!(h.calistir(SN, say), Ok(1));
        assert_eq!(h.calistir(SN, say), Ok(2)); // ayni isci
        assert!(t.elapsed() < Duration::from_millis(1200));
    }

    #[test]
    fn suresi_dolan_eylem_sonradan_yapilmaz() {
        let h = Havuz::new(|| Ok(()));
        let yapildi = Arc::new(AtomicBool::new(false));
        let y = yapildi.clone();
        let r = h.calistir(Duration::from_millis(30), move |_, ip| {
            uyu(150);
            ip.basla()?;
            y.store(true, Ordering::SeqCst);
            Ok(())
        });
        assert_eq!(r, Err(Error::Timeout));
        uyu(300);
        assert!(!yapildi.load(Ordering::SeqCst));
    }

    #[test]
    fn panik_ve_kurulum_hatasi_cagirana_doner() {
        let h = Havuz::new(|| Ok(()));
        let r: Result<()> = h.calistir(SN, |_, _| panic!("beklenen test panigi"));
        assert!(matches!(r, Err(Error::Os(_))));
        assert_eq!(h.calistir(SN, |_, _| Ok(5)), Ok(5));
        let h: Havuz<()> = Havuz::new(|| Err(Error::Unsupported("x".into())));
        for _ in 0..3 {
            assert_eq!(h.calistir(SN, |_, _| Ok(5)), Err(Error::Unsupported("x".into())));
        }
    }

    #[test]
    fn kurulamayan_isciye_yeni_is_verilmez() {
        let h: Havuz<()> = Havuz::new(|| Err(Error::Unsupported("x".into())));
        for _ in 0..500 {
            assert_eq!(h.calistir(SN, |_, _| Ok(5)), Err(Error::Unsupported("x".into())));
        }
    }

    #[test]
    fn yavas_acilis_isin_suresini_yemez() {
        let h = Havuz::new(|| {
            uyu(300);
            Ok(1u32)
        });
        assert_eq!(h.calistir(Duration::from_millis(150), say), Ok(2));
    }

    #[test]
    fn isci_sayisi_sinirli() {
        let h = Havuz::new(|| Ok(()));
        for _ in 0..EN_COK {
            let _ = h.calistir(Duration::from_millis(1), |_, _| {
                uyu(900);
                Ok(())
            });
        }
        assert!(matches!(h.calistir(SN, |_, _| Ok(())), Err(Error::Os(_))));
        uyu(1200);
        assert_eq!(h.calistir(SN, |_, _| Ok(())), Ok(()));
    }
}
