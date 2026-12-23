//! Acilis temizligi (#10: eski gecici OCR/kirpma dosyalari + JSONL gunluk rotasyonu)
//! ve dahili hiz profili (#20: `tani_hiz` milisaniye tablosu).
use crate::ayarlar::Ayarlar;
use motor::{Engine, ObserveOptions};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

const GECICI_YAS: Duration = Duration::from_secs(5 * 60);
const GUNLUK_SINIR_BAYT: u64 = 1024 * 1024;
const GUNLUK_SON_SATIR: usize = 500;
const GUNLUK_DOSYALARI: &[&str] = &["gecmis.jsonl", "sure.jsonl", "kararlar.jsonl"];

fn veri_klasoru() -> Option<PathBuf> {
    crate::veri_klasoru_yolu().map(|d| d.join("Ajan"))
}

fn gecici_dosya_mi(ad: &str) -> bool {
    let k = ad.to_ascii_lowercase();
    (k.starts_with("ajan_ocr_") || k.starts_with("ajan_kirp_")) && k.ends_with(".jpg")
}

/// Verilen klasordeki `en_fazla_yas` suresinden eski `ajan_ocr_*.jpg` ve `ajan_kirp_*.jpg` dosyalarini siler.
pub(crate) fn gecici_temizle(klasor: &Path, en_fazla_yas: Duration) -> usize {
    let simdi = SystemTime::now();
    let Ok(rd) = fs::read_dir(klasor) else {
        return 0;
    };
    let mut silinen = 0usize;
    for entry in rd.flatten() {
        let ad = entry.file_name();
        if !gecici_dosya_mi(&ad.to_string_lossy()) {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let Ok(mtime) = meta.modified() else {
            continue;
        };
        let Ok(yas) = simdi.duration_since(mtime) else {
            continue;
        };
        if yas >= en_fazla_yas && fs::remove_file(entry.path()).is_ok() {
            silinen += 1;
        }
    }
    silinen
}

/// Dosya `sinir_bayt` boyutunu asiyorsa yalniz son `son_satir` satiri birakarak yerinde kirpar.
pub(crate) fn gunluk_kirp(yol: &Path, sinir_bayt: u64, son_satir: usize) -> bool {
    let Ok(meta) = fs::metadata(yol) else {
        return false;
    };
    if !meta.is_file() || meta.len() <= sinir_bayt {
        return false;
    }
    // Baska Ajan sureci dosyayi yaziyorsa yerine yenisi konunca onun satirlari kaybolurdu; sonraki acilisa kalir.
    let mut ac = fs::OpenOptions::new();
    ac.read(true);
    #[cfg(windows)]
    std::os::windows::fs::OpenOptionsExt::share_mode(&mut ac, 0);
    let mut ham = Vec::new();
    if !ac.open(yol).is_ok_and(|mut f| std::io::Read::read_to_end(&mut f, &mut ham).is_ok()) {
        return false;
    }
    let metin = String::from_utf8_lossy(&ham);
    let satirlar: Vec<&str> = metin.lines().collect();
    let bas = satirlar.len().saturating_sub(son_satir);
    let mut cikti = String::new();
    for s in &satirlar[bas..] {
        cikti.push_str(s);
        cikti.push('\n');
    }
    crate::dosya::atomik_yaz(yol, cikti).is_ok()
}

/// Acilista 5 dakikadan eski `ajan_ocr_*.jpg` / `ajan_kirp_*.jpg` gecici dosyalarini temizler
/// ve `%LOCALAPPDATA%\Ajan\` altindaki 1 MB'i asan JSONL gunluklerini son 500 satira indirir.
pub fn baslangic_temizligi() {
    let _ = gecici_temizle(&std::env::temp_dir(), GECICI_YAS);
    if let Some(klasor) = veri_klasoru() {
        for ad in GUNLUK_DOSYALARI {
            let _ = gunluk_kirp(&klasor.join(ad), GUNLUK_SINIR_BAYT, GUNLUK_SON_SATIR);
        }
    }
}

/// Ekran yakalama, UIA agaci, yerel Ollama TCP pingi, semantik indeks (soguk/sicak)
/// ve Whisper DLL + FP16 model varligini olcup temiz bir milisaniye tablosu doner.
pub fn hiz_profili(engine: &Engine, ayar: &Ayarlar) -> String {
    let toplam_bas = Instant::now();

    // 1. Ekran yakalama (image: true) — soguk ve sicak (DXGI onbellekli) olcum
    let mut son_jpeg: Option<Vec<u8>> = None;
    let t0 = Instant::now();
    let ekran_satir = match engine.observe(&ObserveOptions {
        image: true,
        ..Default::default()
    }) {
        Ok(o) => {
            let soguk_ms = t0.elapsed().as_millis();
            let soguk_cap = o.timing.capture_ms;
            let kb = o.frame.as_ref().map_or(0, |f| f.jpeg.len() / 1024);
            let ogeler = o.elements.len();
            son_jpeg = o.frame.map(|f| f.jpeg);

            let t1 = Instant::now();
            let sicak_bilgi = match engine.observe(&ObserveOptions {
                image: true,
                ..Default::default()
            }) {
                Ok(o2) => format!(
                    "sıcak {} ms (yakala {} ms)",
                    t1.elapsed().as_millis(),
                    o2.timing.capture_ms
                ),
                Err(_) => "sıcak -".into(),
            };
            format!(
                "soğuk {soguk_ms} ms (yakala {soguk_cap} ms) / {sicak_bilgi}, {kb} KB, {ogeler} öğe"
            )
        }
        Err(e) => format!("hata ({} ms): {e}", t0.elapsed().as_millis()),
    };

    // 1b. Saf Rust WinRT OCR (RAM ici, sifir disk)
    let ocr_satir = match son_jpeg.as_deref() {
        Some(jpeg) => {
            let t0 = Instant::now();
            match crate::goruntu::ekran_ocr_jpeg(jpeg) {
                Ok(metin) => {
                    let ms = t0.elapsed().as_millis();
                    let satir_say = metin.lines().filter(|l| !l.trim().is_empty()).count();
                    let kar = metin.chars().count();
                    format!("{ms} ms ({satir_say} satır, {kar} karakter)")
                }
                Err(e) => format!("hata ({} ms): {e}", t0.elapsed().as_millis()),
            }
        }
        None => "atlandı (görüntü yok)".into(),
    };

    // 2. UIA oge agaci (image: false)
    let t0 = Instant::now();
    let uia_satir = match engine.observe(&ObserveOptions {
        image: false,
        ..Default::default()
    }) {
        Ok(o) => {
            let ms = t0.elapsed().as_millis();
            format!(
                "{ms} ms (liste {} ms, {} öğe)",
                o.timing.list_ms,
                o.elements.len()
            )
        }
        Err(e) => format!("hata ({} ms): {e}", t0.elapsed().as_millis()),
    };

    // 3. Yerel Ollama TCP ping
    let t0 = Instant::now();
    let ollama_ok = crate::api::ollama_hazir(&ayar.ollama_url);
    let ollama_ms = t0.elapsed().as_millis();
    let ollama_satir = format!(
        "{ollama_ms} ms ({} · {})",
        if ollama_ok { "açık" } else { "kapalı" },
        ayar.ollama_url
    );

    // 4. Semantik indeks yukleme & arama (soguk / sicak)
    let t_soguk = Instant::now();
    let r_soguk = crate::hafiza::ara(ayar, "not", 3);
    let soguk_ms = t_soguk.elapsed().as_millis();

    let t_sicak = Instant::now();
    let r_sicak = crate::hafiza::ara(ayar, "not", 3);
    let sicak_ms = t_sicak.elapsed().as_millis();

    let hafiza_satir = match (&r_soguk, &r_sicak) {
        (Ok(a), Ok(_)) => format!("soğuk {soguk_ms} ms / sıcak {sicak_ms} ms ({} sonuç)", a.len()),
        (Err(e), _) | (_, Err(e)) => {
            format!("hata (soğuk {soguk_ms} ms / sıcak {sicak_ms} ms): {e}")
        }
    };

    // 5. Whisper DLL + FP16 model varlik kontrolu
    let t0 = Instant::now();
    let whisper_satir = match crate::ses_ayar::secili().bul() {
        Some((dll, model)) => {
            let ms = t0.elapsed().as_millis();
            let dll_ad = dll
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("ajan_ses.dll");
            let model_ad = model
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("bilinmiyor");
            let fp16_mi = model_ad.eq_ignore_ascii_case(ses::yazi::MODEL);
            let bicim = if fp16_mi { "FP16" } else { "yedek/nicemli" };
            let mb = fs::metadata(&model)
                .map(|m| m.len() / (1024 * 1024))
                .unwrap_or(0);
            format!("{ms} ms (hazır · {dll_ad} + {model_ad} [{bicim}, {mb} MB])")
        }
        None => {
            let ms = t0.elapsed().as_millis();
            format!(
                "{ms} ms (eksik · ajan_ses.dll veya {} bulunamadı)",
                ses::yazi::MODEL
            )
        }
    };

    let toplam_ms = toplam_bas.elapsed().as_millis();
    format!(
        "**Hız Profili (tani_hiz)**\n\
         - `Ekran Yakalama ` — {ekran_satir}\n\
         - `WinRT OCR      ` — {ocr_satir}\n\
         - `UIA Öğe Ağacı  ` — {uia_satir}\n\
         - `Ollama TCP Ping` — {ollama_satir}\n\
         - `Semantik İndeks` — {hafiza_satir}\n\
         - `Whisper Ses    ` — {whisper_satir}\n\
         Toplam ölçüm: {toplam_ms} ms"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;
    use std::io::Write;

    #[test]
    fn gecici_dosya_adi_eslesmesi() {
        assert!(gecici_dosya_mi("ajan_ocr_1234.jpg"));
        assert!(gecici_dosya_mi("ajan_kirp_9876.JPG"));
        assert!(!gecici_dosya_mi("ajan_ocr_1234.png"));
        assert!(!gecici_dosya_mi("ajan_baska_1.jpg"));
        assert!(!gecici_dosya_mi("ekran.jpg"));
    }

    #[test]
    fn gunluk_rotasyon_son_n_satiri_korur() {
        let yol = std::env::temp_dir().join(format!(
            "ajan-temizlik-rot-test-{}.jsonl",
            std::process::id()
        ));
        let _ = fs::remove_file(&yol);

        // Sinirin altindaki kucuk dosya degistirilmez.
        fs::write(&yol, "{\"i\":1}\n{\"i\":2}\n").unwrap();
        assert!(!gunluk_kirp(&yol, 1024, 5));
        assert_eq!(fs::read_to_string(&yol).unwrap().lines().count(), 2);

        // 1 MB sinirini asan 1200 satirlik dosya son 500 satira kirpilir.
        let dolgu = "x".repeat(1000);
        {
            let mut f = File::create(&yol).unwrap();
            for i in 0..1200usize {
                writeln!(f, "{{\"i\":{i},\"d\":\"{dolgu}\"}}").unwrap();
            }
        }
        assert!(fs::metadata(&yol).unwrap().len() > GUNLUK_SINIR_BAYT);
        #[cfg(windows)]
        {
            let _yazan = fs::OpenOptions::new().append(true).open(&yol).unwrap();
            assert!(!gunluk_kirp(&yol, GUNLUK_SINIR_BAYT, GUNLUK_SON_SATIR), "yazilan gunluk kirpilmaz");
        }
        assert!(gunluk_kirp(&yol, GUNLUK_SINIR_BAYT, GUNLUK_SON_SATIR));

        let icerik = fs::read_to_string(&yol).unwrap();
        let satirlar: Vec<&str> = icerik.lines().collect();
        let _ = fs::remove_file(&yol);

        assert_eq!(satirlar.len(), GUNLUK_SON_SATIR);
        assert!(satirlar[0].starts_with("{\"i\":700,"));
        assert!(satirlar[GUNLUK_SON_SATIR - 1].starts_with("{\"i\":1199,"));
    }

    #[test]
    fn eski_gecici_dosyalari_temizler_yenileri_korur() {
        let dir = std::env::temp_dir().join(format!(
            "ajan-temizlik-dir-test-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let simdi = SystemTime::now();
        let eski_zaman = simdi - Duration::from_secs(10 * 60);

        let eski_ocr = dir.join("ajan_ocr_111.jpg");
        let eski_kirp = dir.join("ajan_kirp_222.jpg");
        let yeni_ocr = dir.join("ajan_ocr_333.jpg");
        let ilgisiz = dir.join("baska_dosya.jpg");

        for yol in [&eski_ocr, &eski_kirp, &ilgisiz] {
            let f = File::create(yol).unwrap();
            f.set_modified(eski_zaman).unwrap();
        }
        fs::write(&yeni_ocr, b"yeni").unwrap();

        let silinen = gecici_temizle(&dir, GECICI_YAS);

        assert_eq!(silinen, 2);
        assert!(!eski_ocr.exists());
        assert!(!eski_kirp.exists());
        assert!(yeni_ocr.exists());
        assert!(ilgisiz.exists());

        let _ = fs::remove_dir_all(&dir);
    }
}
