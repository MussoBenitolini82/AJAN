//! Gercek model ile: Tolga sesinin okudugu dosya yaziya cevrilir. Mikrofon kullanilmaz.
//! AJAN_SES_DENEME=dosya.wav (16 kHz, tek kanal, 16 bit) verilirse calisir.
use std::time::Instant;

#[test]
fn dosyadan_yaziya() {
    let Some(wav) = std::env::var_os("AJAN_SES_DENEME") else { return };
    let b = std::fs::read(wav).unwrap();
    let veri = b.windows(4).position(|w| w == b"data").unwrap() + 8;
    let ses: Vec<f32> = b[veri..].as_chunks::<2>().0.iter().map(|c| i16::from_le_bytes(*c) as f32 / 32768.0).collect();
    let Some((dll, model)) = ses::yazi::bul() else { return };
    let t = Instant::now();
    let mut y = ses::yazi::Yazici::yukle(&dll, &model).unwrap();
    println!("yukleme {} ms", t.elapsed().as_millis());
    for _ in 0..2 {
        let t = Instant::now();
        let m = y.yaziya(&ses).unwrap();
        println!("{:.1} sn ses -> {} ms: {m}", ses.len() as f32 / 16000.0, t.elapsed().as_millis());
    }
}
