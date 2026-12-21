//! Gercek mikrofon testi. Varsayilan olarak calismaz; yalniz kullanici bilgisayarin
//! basindayken elle calistirilir:
//! `cargo test -p ses --test kayit -- --ignored --nocapture`

use std::time::{Duration, Instant};

use ses::kayit::{dinle, Ayar};

#[test]
#[ignore = "gercek mikrofonu acar; yalniz kullanici basindayken elle calistirin"]
fn gercek_mikrofondan_dinle() {
    let ayar = Ayar { baslama_bekle: Duration::from_secs(8), ..Ayar::default() };
    let bas = Instant::now();
    let sonuc = dinle(&ayar, &|| false);
    let gecen = bas.elapsed().as_millis();
    match sonuc {
        Ok(Some(ses)) => {
            assert!(!ses.is_empty());
            assert!(ses.iter().all(|v| v.is_finite() && (-1.0..=1.0).contains(v)));
            // Yalniz sayi/sure basilir; ses icerigi hicbir yere yazilmaz.
            eprintln!("ornek={} sure_ms={} toplam_ms={}", ses.len(), ses.len() / 16, gecen);
        }
        Ok(None) => eprintln!("konusma_yok toplam_ms={gecen}"),
        Err(e) => panic!("{e}"),
    }
}

#[test]
#[ignore = "gercek mikrofonu acar; yalniz kullanici basindayken elle calistirin"]
fn gercek_mikrofon_iptal_hizli() {
    let bas = Instant::now();
    let iptal = || bas.elapsed() > Duration::from_millis(300);
    let sonuc = dinle(&Ayar::default(), &iptal);
    let gecen = bas.elapsed();
    // Ses icerigi basilmasin diye yalniz hata metni ya da uzunluk gosterilir.
    match &sonuc {
        Ok(None) => {}
        Ok(Some(s)) => panic!("iptale ragmen kayit dondu: ornek={}", s.len()),
        Err(e) => panic!("{e}"),
    }
    eprintln!("iptal_ms={}", gecen.as_millis());
    assert!(gecen < Duration::from_millis(300 + 200));
}
