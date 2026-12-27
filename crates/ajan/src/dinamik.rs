//! GPU'yu uygulama adindan bagimsiz izle. Komut yolunda sensor veya ag sorgusu yok.
use crate::ayarlar::Ayarlar;
use std::sync::{
    atomic::{AtomicBool, Ordering::SeqCst},
    RwLock,
};
use std::time::Duration;

static YER_AC: AtomicBool = AtomicBool::new(false);
static ELLE: AtomicBool = AtomicBool::new(false);
static IZLENIYOR: AtomicBool = AtomicBool::new(false);
static KULLANILDI: AtomicBool = AtomicBool::new(false);
static KULLANIM: RwLock<()> = RwLock::new(());

pub fn kullanim() -> std::sync::RwLockReadGuard<'static, ()> {
    let kilit = KULLANIM.read().unwrap_or_else(|e| e.into_inner());
    KULLANILDI.store(true, SeqCst);
    kilit
}

pub fn ara_ver() -> bool {
    ELLE.load(SeqCst) || YER_AC.load(SeqCst)
}

pub fn elle(dur: bool) {
    ELLE.store(dur && IZLENIYOR.load(SeqCst), SeqCst);
}

pub fn durum() -> &'static str {
    if ELLE.load(SeqCst) {
        "Otomatik yükleme duraklatıldı. Sürdürmek için /vram otomatik."
    } else if !IZLENIYOR.load(SeqCst) {
        "Dinamik GPU yönetimi devre dışı."
    } else if ara_ver() {
        "GPU diğer işlere ayrıldı. Yük düşünce model yeniden hazırlanacak."
    } else {
        "Dinamik GPU yönetimi açık."
    }
}

#[derive(Clone, Copy, Debug)]
struct Ornek {
    bos: u64,
    gpu: u32,
    bellek: u32,
    video: u32,
}

#[derive(Default)]
struct Denge {
    agir: u8,
    sakin: u8,
    bekle: bool,
}

// Windows WDDM, talep geldiginde masaustu onbellegini geri alabilir.
// En fazla 1,25 GiB esneklik. Kucuk modellerde en az %75 + 256 MiB kalsin.
fn bosluk(mb: u64) -> u64 {
    (mb * 3 / 4 + 256).max(mb.saturating_sub(1280))
}

impl Denge {
    fn guncelle(&mut self, o: Ornek, gereken: u64) -> bool {
        let yogun = o.gpu >= 55 || o.bellek >= 40 || o.video > 0 || o.bos < 192;
        self.agir = if yogun {
            self.agir.saturating_add(1)
        } else {
            0
        };
        if self.agir >= 2 || o.gpu >= 85 || o.bos < 96 {
            self.bekle = true;
        }
        // Tek bir masaustu cizimi sayaci sifirlamasin. Surekli yukte ise yeniden bekle.
        if !self.bekle || self.agir >= 2 || o.video > 0 || o.gpu >= 85 || o.bos < bosluk(gereken) {
            self.sakin = 0;
        } else if o.gpu < 46 && o.bellek < 30 {
            self.sakin += 1;
        } else {
            self.sakin = self.sakin.saturating_sub(1);
        }
        if self.sakin >= 12 {
            self.bekle = false;
            self.sakin = 0;
        }
        self.bekle
    }
}

fn boyut(a: &Ayarlar, liste: &str, alan: &str) -> Option<u64> {
    let url = format!("{}/api/{liste}", crate::gpu::ollama_base(&a.ollama_url));
    let veri = crate::yerel_http::get_bytes(&url, Duration::from_secs(2)).ok()?;
    let v: serde_json::Value = serde_json::from_slice(&veri).ok()?;
    let ad = a.ollama_model.trim();
    let kayit = v["models"].as_array()?.iter().find(|m| {
        let isim = m["name"].as_str().unwrap_or_default();
        isim == ad || isim.strip_suffix(":latest") == Some(ad)
    });
    match kayit {
        Some(m) => Some(m[alan].as_u64()?.div_ceil(1_048_576)),
        None => Some(0),
    }
}

fn etkin(a: &Ayarlar) -> bool {
    a.ollama_dinamik
        && a.ollama_on_yukle
        && a.ollama_sicak
        && (a.hibrit_yerel
            || matches!(
                a.saglayici.to_ascii_lowercase().as_str(),
                "ollama" | "hibrit"
            ))
        && crate::akis::yerel_sunucu_adresi(&a.ollama_url).is_some()
}

pub fn izle(ilk: Ayarlar) {
    if !etkin(&ilk) {
        if ilk.ollama_on_yukle {
            crate::api::ollama_on_yukle(&ilk);
        }
        return;
    }
    let Some(sensor) = nvml::ac() else {
        crate::api::ollama_on_yukle(&ilk);
        return;
    };
    dongu(ilk, sensor, Duration::from_secs(1));
}

fn dongu(ilk: Ayarlar, sensor: impl Fn() -> Option<Ornek>, sure: Duration) {
    IZLENIYOR.store(true, SeqCst);
    let mut denge = Denge::default();
    let mut gereken = 0;
    let mut hazirla = true;
    let mut ara = 0u8;
    let mut hatalar = 0u8;
    loop {
        let a = Ayarlar::yukle();
        if !etkin(&a) || a.ollama_url != ilk.ollama_url || a.ollama_model != ilk.ollama_model {
            break;
        }
        if ELLE.load(SeqCst) {
            hazirla = true;
            denge = Denge::default();
            ara = 0;
        } else if let Some(o) = sensor() {
            hatalar = 0;
            // Yerel uretim kendi yukunu baska bir uygulama sanmasin.
            if let Ok(kilit) = KULLANIM.try_write().or_else(|e| match e {
                std::sync::TryLockError::Poisoned(p) => Ok(p.into_inner()),
                _ => Err(()),
            }) {
                // NVML ortalamasi son uretilen tokeni veya yuklemeyi de kapsayabilir.
                let o = if KULLANILDI.swap(false, SeqCst) {
                    Ornek {
                        gpu: 0,
                        bellek: 0,
                        ..o
                    }
                } else {
                    o
                };
                let once = denge.bekle;
                let bekle = denge.guncelle(o, gereken);
                if bekle != once {
                    ara = 0;
                }
                if bekle && gereken == 0 {
                    gereken = boyut(&a, "tags", "size").unwrap_or(0);
                }
                YER_AC.store(bekle, SeqCst);
                if ara > 0 {
                    ara -= 1;
                } else if bekle {
                    hazirla = true;
                    ara = 4;
                    if let Some(mb) = boyut(&a, "ps", "size_vram") {
                        if mb > 0 {
                            gereken = mb;
                            crate::gpu::model_bosalt(
                                &crate::gpu::ollama_base(&a.ollama_url),
                                a.ollama_model.trim(),
                            );
                        }
                    }
                } else if hazirla && denge.agir == 0 {
                    drop(kilit);
                    let yuklu = boyut(&a, "ps", "size_vram").unwrap_or(0);
                    if yuklu == 0 && gereken == 0 {
                        gereken = boyut(&a, "tags", "size").unwrap_or(0);
                    }
                    if yuklu == 0 && o.bos < bosluk(gereken) {
                        denge.bekle = true;
                        YER_AC.store(true, SeqCst);
                    } else if !ELLE.load(SeqCst) {
                        crate::api::ollama_on_yukle(&a);
                        KULLANILDI.store(true, SeqCst);
                        if ELLE.load(SeqCst) {
                            crate::gpu::model_bosalt(
                                &crate::gpu::ollama_base(&a.ollama_url),
                                a.ollama_model.trim(),
                            );
                        }
                        hazirla = boyut(&a, "ps", "size_vram").unwrap_or(0) == 0;
                        ara = if hazirla { 29 } else { 0 };
                    }
                }
            }
        } else {
            hatalar += 1;
            if hatalar >= 5 {
                break;
            }
        }
        std::thread::sleep(sure);
    }
    IZLENIYOR.store(false, SeqCst);
    ELLE.store(false, SeqCst);
    YER_AC.store(false, SeqCst);
}

#[cfg(windows)]
mod nvml {
    use super::Ornek;
    use std::ffi::c_void;
    type Handle = *mut c_void;
    type Okuma = unsafe extern "C" fn(Handle, *mut u32, *mut u32) -> i32;
    #[link(name = "kernel32")]
    extern "system" {
        fn LoadLibraryExW(name: *const u16, file: Handle, flags: u32) -> Handle;
        fn GetProcAddress(module: Handle, name: *const u8) -> *mut c_void;
        fn FreeLibrary(module: Handle) -> i32;
    }
    struct Kitap(Handle, Option<unsafe extern "C" fn() -> i32>);
    impl Drop for Kitap {
        fn drop(&mut self) {
            unsafe {
                if let Some(kapat) = self.1 {
                    kapat();
                }
                FreeLibrary(self.0);
            }
        }
    }
    pub(super) fn ac() -> Option<impl Fn() -> Option<Ornek>> {
        // NVML v1 memory: total, free, used (uint64). Utilization: gpu, memory (uint32).
        // Sistem dizinindeki surucu, yalniz izleyici is parcaciginda kullanilir.
        unsafe {
            let ad: Vec<u16> = "nvml.dll\0".encode_utf16().collect();
            let h = LoadLibraryExW(ad.as_ptr(), std::ptr::null_mut(), 0x800);
            if h.is_null() {
                return None;
            }
            let mut kitap = Kitap(h, None);
            macro_rules! al {
                ($isim:literal, $tur:ty) => {{
                    let p = GetProcAddress(h, concat!($isim, "\0").as_ptr());
                    if p.is_null() {
                        return None;
                    }
                    std::mem::transmute::<*mut c_void, $tur>(p)
                }};
            }
            let basla = al!("nvmlInit_v2", unsafe extern "C" fn() -> i32);
            let kapat = al!("nvmlShutdown", unsafe extern "C" fn() -> i32);
            let bul = al!(
                "nvmlDeviceGetHandleByIndex_v2",
                unsafe extern "C" fn(u32, *mut Handle) -> i32
            );
            let bellek = al!(
                "nvmlDeviceGetMemoryInfo",
                unsafe extern "C" fn(Handle, *mut u64) -> i32
            );
            let oran = al!(
                "nvmlDeviceGetUtilizationRates",
                unsafe extern "C" fn(Handle, *mut u32) -> i32
            );
            let kodla = al!("nvmlDeviceGetEncoderUtilization", Okuma);
            let coz = al!("nvmlDeviceGetDecoderUtilization", Okuma);
            if basla() != 0 {
                return None;
            }
            kitap.1 = Some(kapat);
            let mut gpu = std::ptr::null_mut();
            if bul(0, &mut gpu) != 0 {
                return None;
            }
            Some(move || {
                let _canli = &kitap;
                let (mut m, mut u) = ([0u64; 3], [0u32; 2]);
                if bellek(gpu, m.as_mut_ptr()) != 0 || oran(gpu, u.as_mut_ptr()) != 0 {
                    return None;
                }
                let video = |oku: Okuma| {
                    let (mut yuzde, mut sure) = (0, 0);
                    if oku(gpu, &mut yuzde, &mut sure) == 0 {
                        yuzde
                    } else {
                        0
                    }
                };
                Some(Ornek {
                    bos: m[1] / 1_048_576,
                    gpu: u[0],
                    bellek: u[1],
                    video: video(kodla).max(video(coz)),
                })
            })
        }
    }
}
#[cfg(not(windows))]
mod nvml {
    pub(super) fn ac() -> Option<fn() -> Option<super::Ornek>> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const BOS: Ornek = Ornek {
        bos: 6000,
        gpu: 12,
        bellek: 6,
        video: 0,
    };

    #[test]
    fn uygulamadan_bagimsiz_yuk_ve_sakinlesme() {
        for o in [
            Ornek { gpu: 55, ..BOS },
            Ornek { video: 1, ..BOS },
            Ornek { bellek: 60, ..BOS },
            Ornek { bos: 160, ..BOS },
        ] {
            let mut d = Denge::default();
            assert!(!d.guncelle(o, 5053));
            assert!(!d.guncelle(BOS, 5053));
            assert!(!d.guncelle(o, 5053));
            assert!(d.guncelle(o, 5053));
            for _ in 0..20 {
                assert!(d.guncelle(Ornek { bos: 3900, ..BOS }, 5053));
            }
            for _ in 0..11 {
                assert!(d.guncelle(BOS, 5053));
            }
            assert!(!d.guncelle(BOS, 5053));
        }
    }

    #[test]
    fn windows_masaustu_onbelleginde_model_geri_gelebilir() {
        let mut d = Denge {
            bekle: true,
            ..Denge::default()
        };
        let hafif = Ornek {
            bos: 4129,
            gpu: 40,
            ..BOS
        };
        for _ in 0..8 {
            assert!(d.guncelle(hafif, 5053));
        }
        assert!(d.guncelle(Ornek { gpu: 52, ..hafif }, 5053));
        for _ in 0..4 {
            assert!(d.guncelle(hafif, 5053));
        }
        assert!(!d.guncelle(hafif, 5053));
        assert!(bosluk(12000) >= 10720);
    }

    #[test]
    fn kritik_yuk_hemen_yer_acar() {
        for o in [Ornek { gpu: 87, ..BOS }, Ornek { bos: 80, ..BOS }] {
            assert!(Denge::default().guncelle(o, 0));
        }
        let mut d = Denge::default();
        for _ in 0..60 {
            assert!(!d.guncelle(
                Ornek {
                    gpu: 34,
                    bos: 322,
                    ..BOS
                },
                5053
            ));
        }
    }

    #[test]
    fn yalniz_yerel_sicak_model() {
        let mut a = Ayarlar {
            ollama_sicak: true,
            ollama_on_yukle: true,
            ollama_dinamik: true,
            ..Ayarlar::default()
        };
        assert!(etkin(&a));
        a.ollama_url = "http://192.168.1.5:11434".into();
        assert!(!etkin(&a));
    }

    #[test]
    #[ignore = "Yerel NVIDIA ve Ollama donanimi. Yalniz ayri deneme profiliyle."]
    fn dinamik_canli_dongu() {
        if std::env::var("AJAN_DINAMIK_CANLI").as_deref() != Ok("11584") {
            return;
        }
        let yol = Ayarlar::yol().unwrap();
        std::fs::create_dir_all(yol.parent().unwrap()).unwrap();
        let ayar = Ayarlar {
            ollama_url: "http://127.0.0.1:11584/v1".into(),
            ollama_model: "qwen3:8b".into(),
            ollama_sicak: true,
            ollama_dinamik: true,
            ollama_on_yukle: true,
            ..Ayarlar::default()
        };
        std::fs::write(&yol, serde_json::to_vec(&ayar).unwrap()).unwrap();
        let a = Ayarlar::yukle();
        assert!(
            etkin(&a)
                && a.ollama_model == "qwen3:8b"
                && a.ollama_url == "http://127.0.0.1:11584/v1"
        );
        println!("NVML {:?}", nvml::ac().unwrap()().unwrap());
        KULLANILDI.store(false, SeqCst);
        let s = std::cell::Cell::new(0);
        dongu(
            a.clone(),
            || {
                let i = s.get();
                s.set(i + 1);
                match i {
                    0 => Some(Ornek { gpu: 99, ..BOS }),
                    1 => {
                        assert!(ara_ver());
                        assert_eq!(boyut(&a, "ps", "size_vram"), Some(0));
                        println!("yukte model bosaltildi");
                        Some(BOS)
                    }
                    2..=12 => Some(BOS),
                    _ => None,
                }
            },
            Duration::from_millis(100),
        );
        assert!(boyut(&a, "ps", "size_vram").unwrap() > 0);
        println!("model geri yuklendi");
    }
}
