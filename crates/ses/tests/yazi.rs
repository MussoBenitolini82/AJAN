//! Gercek model ile: Tolga sesinin okudugu dosya yaziya cevrilir. Mikrofon kullanilmaz.
//! AJAN_SES_DENEME=dosya.wav (16 kHz, tek kanal, 16 bit) verilirse calisir; DLL, AJAN_SES_DLL ile secilebilir.
use std::time::Instant;

#[test]
fn dosyadan_yaziya() {
    let Some(wav) = std::env::var_os("AJAN_SES_DENEME") else { return };
    let b = std::fs::read(wav).unwrap();
    let veri = b.windows(4).position(|w| w == b"data").unwrap() + 8;
    let ses: Vec<f32> = b[veri..].as_chunks::<2>().0.iter().map(|c| i16::from_le_bytes(*c) as f32 / 32768.0).collect();
    let secilen = std::env::var_os("AJAN_SES_DLL").map(std::path::PathBuf::from);
    let model = std::env::var_os("AJAN_WHISPER_MODEL").map(std::path::PathBuf::from);
    let Some((dll, model)) = secilen.zip(model).or_else(ses::yazi::bul) else { return };
    let t = Instant::now();
    let mut y = ses::yazi::Yazici::yukle(&dll, &model).unwrap();
    println!("yukleme {} ms", t.elapsed().as_millis());
    for _ in 0..2 {
        let t = Instant::now();
        let m = y.yaziya(&ses).unwrap();
        assert!(!m.is_empty());
        println!("{:.1} sn ses -> {} ms: {m}", ses.len() as f32 / 16000.0, t.elapsed().as_millis());
    }
    // Secilebilir ayarla ceviri eski DLL'de de calisir; guveni yalniz yenisi verir.
    let c = y.cevir(&ses, &ses::yazi::Cozme::default(), Some("Ajan."), &Default::default()).unwrap();
    println!("olculur: {}, {c:?}", y.olculur());
    assert!(!c.metin.is_empty() && c.sozler.is_empty() != y.olculur());
    // Suren ceviri disaridan hemen birakilabilir.
    if y.yarida_kesilir() {
        let iptal = std::sync::atomic::AtomicBool::new(false);
        std::thread::scope(|s| {
            s.spawn(|| {
                std::thread::sleep(std::time::Duration::from_millis(60));
                iptal.store(true, std::sync::atomic::Ordering::SeqCst);
            });
            let t = Instant::now();
            assert!(y.yaziya_iptalli(&ses, None, &iptal).is_err());
            println!("iptal: {} ms", t.elapsed().as_millis() - 60);
        });
        assert!(!y.yaziya(&ses).unwrap().is_empty(), "iptalden sonra calisir");
    }
}

/// Birakilan model bellegi geri veriyor mu? AJAN_BELLEK_OLC=1, AJAN_SES_DLL ve AJAN_WHISPER_MODEL verilirse calisir.
/// Ses olarak sentetik ton verilir; mikrofon ve hoparlor kullanilmaz.
#[cfg(windows)]
#[test]
fn birakilan_model_bellegi_geri_verir() {
    #[repr(C)]
    #[derive(Default)]
    struct Sayac {
        cb: u32,
        hata: u32,
        // en yuksek calisma kumesi, calisma kumesi, 4 havuz sayaci, ayrilan, en yuksek ayrilan
        deger: [usize; 8],
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> isize;
        fn K32GetProcessMemoryInfo(surec: isize, sayac: *mut Sayac, cb: u32) -> i32;
    }
    if std::env::var_os("AJAN_BELLEK_OLC").is_none() {
        return;
    }
    let yol = |ad| std::env::var_os(ad).map(std::path::PathBuf::from).unwrap();
    let (dll, model) = (yol("AJAN_SES_DLL"), yol("AJAN_WHISPER_MODEL"));
    // (calisma kumesi, ayrilan, ekran kartinda kullanilan) MB
    let olc = |ne: &str| {
        let cb = std::mem::size_of::<Sayac>() as u32;
        let mut s = Sayac { cb, ..Default::default() };
        assert_ne!(unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut s, cb) }, 0);
        let vram = std::process::Command::new("nvidia-smi").args(["--query-gpu=memory.used", "--format=csv,noheader,nounits"]).output();
        let vram = vram.ok().and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse::<usize>().ok());
        let (ram, ayrilan) = (s.deger[1] >> 20, s.deger[6] >> 20);
        println!("{ne}: RAM {ram} MB, ayrilan {ayrilan} MB, ekran karti {vram:?} MB");
        (ayrilan, vram)
    };
    let ses: Vec<f32> = (0..48_000).map(|i| (i as f32 * 0.08).sin() * 0.2).collect();
    olc("basta");
    let mut bos = Vec::new();
    for tur in 1..=3 {
        let t = Instant::now();
        let mut y = ses::yazi::Yazici::yukle(&dll, &model).unwrap();
        println!("{tur}. yukleme {} ms", t.elapsed().as_millis());
        assert_eq!(ses::yazi::yuklu_sayisi(), 1);
        let t = Instant::now();
        y.yaziya(&ses).unwrap();
        println!("ceviri {} ms", t.elapsed().as_millis());
        let dolu = olc("yuklu");
        let t = Instant::now();
        drop(y);
        println!("birakma {} ms", t.elapsed().as_millis());
        assert_eq!(ses::yazi::yuklu_sayisi(), 0);
        std::thread::sleep(std::time::Duration::from_secs(1));
        let b = olc("birakildi");
        assert!(b.0 + 500 < dolu.0, "ayrilan bellek geri verilmedi");
        bos.push(b.0);
    }
    assert!(bos[2] < bos[0] + 100, "her turda bellek sizdi: {bos:?}");
}
