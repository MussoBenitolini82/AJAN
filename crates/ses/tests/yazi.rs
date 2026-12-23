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
