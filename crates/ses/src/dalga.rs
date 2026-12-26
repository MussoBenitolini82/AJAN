//! Parca parca gelen sesi (48 kHz s16 tek kanal) araliksiz calan cikis hatti: waveOut kuyrugu.
use crate::ema::{BAYT_SN, HIZ};
use std::collections::VecDeque;
use std::time::{Duration, Instant};
use windows::core::PSTR;
use windows::Win32::Media::Audio::{
    waveOutClose, waveOutGetPosition, waveOutOpen, waveOutPrepareHeader, waveOutReset, waveOutUnprepareHeader, waveOutWrite,
    CALLBACK_NULL, HWAVEOUT, WAVEFORMATEX, WAVEHDR, WAVE_FORMAT_PCM, WAVE_MAPPER, WHDR_DONE,
};
use windows::Win32::Media::{MMTIME, TIME_BYTES};

pub trait Cikis {
    /// Parcayi suren sesin ardina ekler; false: aygit calmiyor.
    fn ekle(&mut self, ses: Vec<u8>) -> bool;
    /// Henuz duyulmamis sure; None: aygit koptu.
    fn kalan(&mut self) -> Option<Duration>;
    /// Calani ve bekleyenleri aninda keser.
    fn kes(&mut self);
}

/// Ses kuyruktayken konum bu kadar ilerlemezse aygit kopmustur.
/// En uzun parcadan (4 sn) uzundur: bayt saymayan surucude yalniz biten parca ilerleme gosterir.
const TAKILMA: Duration = Duration::from_secs(5);
/// Butun parcalar bittigi halde konumu sona varmayan surucu icin.
const KUYRUK_SONU: Duration = Duration::from_millis(300);

/// Surucu `bas` ile `ses`i calma bitene dek kullanir: ikisi birlikte, yeri degismeden yasar.
#[repr(C)]
struct Parca {
    bas: WAVEHDR,
    ses: Vec<u8>,
}

pub struct Dalga {
    hat: HWAVEOUT,
    parcalar: VecDeque<*mut Parca>,
    yazilan: u32,
    konum: u32,
    /// Konumun en son ilerledigi an.
    ilerledi: Instant,
}

const BAS: u32 = size_of::<WAVEHDR>() as u32;

impl Dalga {
    /// Varsayilan cikisi acar; duyulur ses vermez.
    pub fn ac() -> Option<Self> {
        let bicim = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_PCM as u16,
            nChannels: 1,
            nSamplesPerSec: HIZ,
            nAvgBytesPerSec: BAYT_SN,
            nBlockAlign: 2,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        let mut hat = HWAVEOUT::default();
        let hata = unsafe { waveOutOpen(Some(&mut hat), WAVE_MAPPER, &bicim, 0, 0, CALLBACK_NULL) };
        if hata != 0 {
            return None;
        }
        let mut d = Self { hat, parcalar: VecDeque::new(), yazilan: 0, konum: 0, ilerledi: Instant::now() };
        // Uyuyan aygit yarim saniyeyi bulan surede uyanir: ilk ses uretilirken uyansin.
        d.ekle(vec![0; BAYT_SN as usize / 20]).then_some(d)
    }

    /// Bastaki bitmis parcalari birakir.
    fn birak(&mut self) {
        while let Some(&p) = self.parcalar.front() {
            // Bayragi surucu degistirir.
            let bitti = unsafe { std::ptr::addr_of!((*p).bas.dwFlags).read_volatile() } & WHDR_DONE != 0;
            if !bitti {
                return;
            }
            self.parcalar.pop_front();
            self.ilerledi = Instant::now();
            self.geri_al(p);
        }
    }

    /// Surucu birakmiyorsa bellek sizdirilir: hala okuyor olabilir.
    fn geri_al(&self, p: *mut Parca) {
        unsafe {
            if waveOutUnprepareHeader(self.hat, std::ptr::addr_of_mut!((*p).bas), BAS) == 0 {
                drop(Box::from_raw(p));
            }
        }
    }
}

impl Cikis for Dalga {
    fn ekle(&mut self, ses: Vec<u8>) -> bool {
        let n = ses.len() as u32;
        if n == 0 {
            return true;
        }
        self.birak();
        if self.parcalar.is_empty() {
            self.ilerledi = Instant::now();
        }
        let p = Box::into_raw(Box::new(Parca { bas: WAVEHDR::default(), ses }));
        unsafe {
            (*p).bas.lpData = PSTR((*p).ses.as_mut_ptr());
            (*p).bas.dwBufferLength = n;
            let bas = std::ptr::addr_of_mut!((*p).bas);
            if waveOutPrepareHeader(self.hat, bas, BAS) != 0 {
                drop(Box::from_raw(p));
                return false;
            }
            if waveOutWrite(self.hat, bas, BAS) != 0 {
                self.geri_al(p);
                return false;
            }
        }
        self.parcalar.push_back(p);
        self.yazilan = self.yazilan.wrapping_add(n);
        true
    }

    fn kalan(&mut self) -> Option<Duration> {
        self.birak();
        let mut t = MMTIME { wType: TIME_BYTES, ..Default::default() };
        let hata = unsafe { waveOutGetPosition(self.hat, &mut t, size_of::<MMTIME>() as u32) };
        if hata != 0 {
            return None;
        }
        // Surucu bayt saymiyorsa bitis yalniz parcalardan bilinir.
        let konum = if t.wType == TIME_BYTES { unsafe { t.u.cb } } else { self.konum };
        if konum != self.konum {
            self.konum = konum;
            self.ilerledi = Instant::now();
        }
        kalan_sure(self.yazilan, konum, self.parcalar.is_empty(), self.ilerledi.elapsed())
    }

    fn kes(&mut self) {
        unsafe { waveOutReset(self.hat) };
        for p in std::mem::take(&mut self.parcalar) {
            self.geri_al(p);
        }
        (self.yazilan, self.konum) = (0, 0);
    }
}

impl Drop for Dalga {
    fn drop(&mut self) {
        self.kes();
        unsafe { waveOutClose(self.hat) };
    }
}

fn kalan_sure(yazilan: u32, konum: u32, parcalar_bitti: bool, duran: Duration) -> Option<Duration> {
    // Konum son parcayi gecebilir; fark isaretli okunur.
    let bayt = (yazilan.wrapping_sub(konum) as i32).max(0) as u64;
    if parcalar_bitti && (bayt == 0 || duran >= KUYRUK_SONU) {
        return Some(Duration::ZERO);
    }
    if !parcalar_bitti && duran >= TAKILMA {
        return None;
    }
    // Sona varilmis ama surucu parcayi henuz birakmamissa bitmis sayilmaz.
    Some(Duration::from_micros((bayt * 1_000_000 / BAYT_SN as u64).max(1)))
}

#[cfg(test)]
mod testler {
    use super::*;

    #[test]
    fn kalan_sure_konumdan_bulunur() {
        let ms = Duration::from_millis;
        assert_eq!(kalan_sure(96_000, 48_000, false, ms(5)), Some(ms(500)));
        // Parcalar tuketilse de aygittaki son ses beklenir.
        assert_eq!(kalan_sure(96_000, 91_200, true, ms(5)), Some(ms(50)));
        assert_eq!(kalan_sure(96_000, 96_000, true, ms(5)), Some(Duration::ZERO));
        assert_eq!(kalan_sure(96_000, 96_010, true, ms(5)), Some(Duration::ZERO));
        // Konumu eksik bildiren surucu sonsuza dek bekletmez.
        assert_eq!(kalan_sure(96_000, 90_000, true, ms(400)), Some(Duration::ZERO));
        // Kuyrukta ses varken duran aygit kopmustur.
        assert_eq!(kalan_sure(96_000, 48_000, false, ms(5100)), None);
        assert!(kalan_sure(96_000, 96_000, false, ms(5)).unwrap() > Duration::ZERO);
        // u32 sayac dolanir.
        assert_eq!(kalan_sure(48_000, 0u32.wrapping_sub(48_000), false, ms(5)), Some(ms(1000)));
    }

    /// Gercek aygitta duyulmayan sessizlik calar; aygit yoksa atlanir.
    #[test]
    fn sessizlik_calinir_ve_kesilir() {
        let b = Instant::now();
        let Some(mut d) = Dalga::ac() else { return };
        println!("açma: {} ms", b.elapsed().as_millis());
        let sessiz = |ms: u32| vec![0u8; (BAYT_SN * ms / 1000) as usize];
        let b = Instant::now();
        assert!(d.ekle(sessiz(150)) && d.ekle(sessiz(100)));
        while d.kalan().expect("aygıt koptu") > Duration::ZERO {
            assert!(b.elapsed() < TAKILMA + Duration::from_secs(2));
            std::thread::sleep(Duration::from_millis(2));
        }
        println!("250 ms ses: {} ms", b.elapsed().as_millis());
        assert!(b.elapsed() >= Duration::from_millis(230), "{:?}", b.elapsed());
        assert!(d.parcalar.is_empty());
        assert!(d.ekle(sessiz(4000)) && d.ekle(sessiz(4000)));
        std::thread::sleep(Duration::from_millis(100));
        assert!(d.kalan().unwrap() > Duration::from_secs(7));
        let b = Instant::now();
        d.kes();
        println!("kesme: {} ms", b.elapsed().as_millis());
        assert!(d.parcalar.is_empty());
        assert_eq!(d.kalan(), Some(Duration::ZERO));
        // Kesilen hat yeniden kullanilir.
        assert!(d.ekle(sessiz(50)));
        assert!(d.kalan().unwrap() > Duration::ZERO);
    }
}
