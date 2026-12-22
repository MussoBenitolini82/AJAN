//! Bilgisayarda calan ses (WASAPI loopback): 16 kHz tek kanal f32 akisi. Loopback sessizlikte
//! paket gondermez; bosluk duvar saatine gore sifirla doldurulur, boylece ornek sayisi gercek
//! sureyi gosterir. Ses hicbir yere yazilmaz.
use std::time::Duration;

/// Dinlerken olanlar; sirayla verilir.
pub enum Olay<'a> {
    /// Aygit acildi, sure sayilmaya basladi.
    Basladi,
    /// 16 kHz tek kanal ses.
    Ses(&'a [f32]),
    /// Aygit koptu; yeniden baglanma deneniyor. Sure islemeye devam eder.
    Koptu,
    Baglandi,
}

/// Bu kadar geride kalinca bosluk doldurulur; sonrasinda `PAY` kadar geride birakilir ki gec
/// gelen paket akisi one gecirmesin.
#[cfg_attr(not(windows), allow(dead_code))]
const BOSLUK: u64 = 16_000 * 3 / 10;
#[cfg_attr(not(windows), allow(dead_code))]
const PAY: u64 = 16_000 / 10;

/// `gecen` surede verilmis olmasi gerekene gore eksik ornek sayisi.
#[cfg_attr(not(windows), allow(dead_code))]
fn bosluk(gecen: Duration, verilen: u64) -> u64 {
    let eksik = ((gecen.as_micros() * 16 / 1000) as u64).saturating_sub(verilen);
    if eksik > BOSLUK {
        eksik - PAY
    } else {
        0
    }
}

/// Varsayilan hoparlorde calani `dur()` true olana dek `ver`e aktarir. Aygit hic acilamazsa ya da
/// kopup `KOPMA_SINIRI` icinde geri gelmezse hata doner; o ana kadarki ses verilmis olur.
pub fn dinle(dur: &dyn Fn() -> bool, ver: &mut dyn FnMut(Olay)) -> Result<(), String> {
    #[cfg(windows)]
    {
        let _com = crate::kayit::wasapi::Com::baslat()?;
        dongu::dinle_ic(dur, ver)
    }
    #[cfg(not(windows))]
    {
        let _ = (dur, ver);
        Err("Bilgisayarın sesini dinleme yalnız Windows'ta var".into())
    }
}

#[cfg(windows)]
mod dongu {
    use super::{bosluk, Olay};
    use crate::kayit::wasapi::{hata, istemci_ac, YuksekOncelik};
    use crate::kayit::{Bicim, Donusturucu};
    use std::time::{Duration, Instant};
    use windows::Win32::Media::Audio::{
        eConsole, eRender, IAudioCaptureClient, IAudioClient, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator,
        AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_STREAMFLAGS_LOOPBACK,
    };
    use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL};

    const UYKU: Duration = Duration::from_millis(20);
    /// Tampon 1 sn: is parcacigi gecikse de ses kaybolmasin (100 ns birimi).
    const TAMPON: i64 = 10_000_000;
    const AYGIT_DENETIM: Duration = Duration::from_secs(2);
    const YENIDEN: Duration = Duration::from_secs(1);
    const KOPMA_SINIRI: Duration = Duration::from_secs(60);
    static SIFIR: [f32; 16_000] = [0.0; 16_000];

    /// Ortak yardimcilarin iletileri mikrofona goredir.
    fn cevir(e: String) -> String {
        e.replace("Mikrofon", "Hoparlör")
    }

    struct Akis {
        istemci: IAudioClient,
        yakala: IAudioCaptureClient,
        bicim: Bicim,
        donustur: Donusturucu,
        kimlik: String,
    }

    impl Drop for Akis {
        fn drop(&mut self) {
            let _ = unsafe { self.istemci.Stop() };
        }
    }

    fn varsayilan(sayici: &IMMDeviceEnumerator) -> Result<(IMMDevice, String), String> {
        let aygit = unsafe { sayici.GetDefaultAudioEndpoint(eRender, eConsole) }
            .map_err(|e| cevir(hata("Hoparlör bulunamadı", &e)))?;
        let kimlik = unsafe {
            let p = aygit.GetId().map_err(|e| cevir(hata("Hoparlör bulunamadı", &e)))?;
            let s = p.to_string().unwrap_or_default();
            CoTaskMemFree(Some(p.0.cast()));
            s
        };
        Ok((aygit, kimlik))
    }

    impl Akis {
        fn ac(sayici: &IMMDeviceEnumerator) -> Result<Akis, String> {
            let (aygit, kimlik) = varsayilan(sayici)?;
            let (istemci, bicim) = istemci_ac(&aygit, AUDCLNT_STREAMFLAGS_LOOPBACK, TAMPON).map_err(cevir)?;
            let yakala = unsafe { istemci.GetService() }.map_err(|e| cevir(hata("Hoparlör dinlenemedi", &e)))?;
            unsafe { istemci.Start() }.map_err(|e| cevir(hata("Hoparlör dinlenemedi", &e)))?;
            Ok(Akis { istemci, yakala, bicim, donustur: Donusturucu::yeni(bicim), kimlik })
        }

        /// Birikmis paketleri `cikti`ya ekler.
        fn oku(&mut self, cikti: &mut Vec<f32>) -> windows::core::Result<()> {
            while unsafe { self.yakala.GetNextPacketSize() }? > 0 {
                let (mut veri, mut cerceve, mut bayrak) = (std::ptr::null_mut(), 0u32, 0u32);
                unsafe { self.yakala.GetBuffer(&mut veri, &mut cerceve, &mut bayrak, None, None) }?;
                if bayrak & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || veri.is_null() {
                    self.donustur.sessiz_besle(cerceve as usize, cikti);
                } else {
                    // GetBuffer..ReleaseBuffer arasinda gecerli; yalniz okunur, saklanmaz.
                    let dilim =
                        unsafe { std::slice::from_raw_parts(veri as *const u8, cerceve as usize * self.bicim.blok) };
                    self.donustur.besle(dilim, cikti);
                }
                unsafe { self.yakala.ReleaseBuffer(cerceve) }?;
            }
            Ok(())
        }
    }

    fn sessizlik(mut n: u64, verilen: &mut u64, ver: &mut dyn FnMut(Olay)) {
        *verilen += n;
        while n > 0 {
            let k = n.min(SIFIR.len() as u64);
            ver(Olay::Ses(&SIFIR[..k as usize]));
            n -= k;
        }
    }

    pub(super) fn dinle_ic(dur: &dyn Fn() -> bool, ver: &mut dyn FnMut(Olay)) -> Result<(), String> {
        let _oncelik = YuksekOncelik::ac();
        let sayici: IMMDeviceEnumerator = unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
            .map_err(|e| cevir(hata("Ses aygıtları listelenemedi", &e)))?;
        let mut akis = Some(Akis::ac(&sayici)?);
        let bas = Instant::now();
        ver(Olay::Basladi);
        let mut verilen = 0u64;
        let mut ornekler: Vec<f32> = Vec::with_capacity(16_000);
        let mut denetim = Instant::now();
        let mut kopma = Instant::now();
        let mut sonuc = Ok(());
        while !dur() {
            std::thread::sleep(UYKU);
            ornekler.clear();
            if let Some(a) = akis.as_mut() {
                let mut saglam = a.oku(&mut ornekler).is_ok();
                // Varsayilan aygit degistiyse eskisi susar, hata vermez: kimlik karsilastirilir.
                if saglam && denetim.elapsed() >= AYGIT_DENETIM {
                    denetim = Instant::now();
                    saglam = varsayilan(&sayici).map_or(true, |(_, k)| k == a.kimlik);
                }
                if !ornekler.is_empty() {
                    verilen += ornekler.len() as u64;
                    ver(Olay::Ses(&ornekler));
                }
                if !saglam {
                    drop(akis.take());
                    akis = Akis::ac(&sayici).ok();
                    if akis.is_none() {
                        (kopma, denetim) = (Instant::now(), Instant::now());
                        ver(Olay::Koptu);
                    }
                }
            } else if denetim.elapsed() >= YENIDEN {
                denetim = Instant::now();
                match Akis::ac(&sayici) {
                    Ok(a) => {
                        akis = Some(a);
                        ver(Olay::Baglandi);
                    }
                    Err(e) if kopma.elapsed() > KOPMA_SINIRI => {
                        sonuc = Err(e);
                        break;
                    }
                    Err(_) => {}
                }
            }
            sessizlik(bosluk(bas.elapsed(), verilen), &mut verilen, ver);
        }
        let toplam = (bas.elapsed().as_micros() * 16 / 1000) as u64;
        sessizlik(toplam.saturating_sub(verilen), &mut verilen, ver);
        sonuc
    }
}

#[cfg(test)]
mod testler {
    use super::*;

    #[test]
    fn bosluk_yalniz_geride_kalinca_dolar() {
        let sn = Duration::from_secs;
        assert_eq!(bosluk(sn(1), 16_000), 0);
        assert_eq!(bosluk(sn(1), 16_000 - 4_800), 0, "paket gecikmesi bosluk sayilmaz");
        assert_eq!(bosluk(sn(10), 16_000), 9 * 16_000 - PAY);
        // Saatten onde giden akis tasmaz.
        assert_eq!(bosluk(sn(1), 20_000), 0);
        // Hep sessiz: saat boyunca hata PAY + BOSLUK'u gecmez.
        let mut v = 0;
        for i in 1..=30_000u64 {
            v += bosluk(Duration::from_millis(i * 20), v);
            assert!((i * 320).abs_diff(v) <= BOSLUK);
        }
    }

    /// `cargo test -p ses --lib -- --ignored loopback --nocapture`: hicbir ses calmaz.
    #[cfg(windows)]
    #[test]
    #[ignore = "gercek hoparlor aygiti ister"]
    fn canli_loopback_suresi() {
        let bas = std::cell::Cell::new(None);
        let (mut ornek, mut tepe) = (0usize, 0f32);
        dinle(&|| bas.get().is_some_and(|b: std::time::Instant| b.elapsed().as_secs() >= 2), &mut |o| match o {
            Olay::Basladi => bas.set(Some(std::time::Instant::now())),
            Olay::Ses(s) => {
                ornek += s.len();
                tepe = s.iter().fold(tepe, |t, x| t.max(x.abs()));
            }
            _ => {}
        })
        .unwrap();
        let sn = ornek as f64 / 16_000.0;
        println!("loopback: {sn:.3} sn, tepe {tepe:.5}");
        assert!((1.9..2.2).contains(&sn), "{sn}");
    }
}
