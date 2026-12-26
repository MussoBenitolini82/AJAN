//! Elle kosulan hiz olcumu: `cargo test --release -p ajan olcum -- --ignored --nocapture`.
use std::hint::black_box;
use std::time::{Duration, Instant};

const SOZLER: &[&str] = &[
    "Chrome'u aç", "sesi biraz kıs", "Ahmet'e geliyorum yaz", "aşağı kaydır", "haberler sekmesine geç",
    "yarın saat dokuzda beni toplantıya hatırlat", "videoyu tam ekran yap", "son gelen e-postayı oku ve bana özetle",
    "youtube'da lofi müzik aç", "bu sayfadaki tabloyu excel'e aktar", "Kaydet'e tıkla", "masaüstündeki resimleri tarihe göre klasörle",
    "bugün hava nasıl olacak", "spotify'da sonraki şarkıya geç", "solidworks'te 20 milimetre küp çiz", "ekranda ne yazıyor",
    "google'da en yakın eczaneyi ara ve yol tarifini aç", "discord'u kapat", "bilgisayarı kilitle", "Mehmet Bey'e yarınki sunumun saatini sor",
];

fn olc(ad: &str, tur: usize, mut f: impl FnMut()) {
    f();
    let mut v: Vec<f64> = (0..9)
        .map(|_| {
            let t = Instant::now();
            for _ in 0..tur {
                f();
            }
            t.elapsed().as_secs_f64() * 1e6 / tur as f64
        })
        .collect();
    v.sort_by(f64::total_cmp);
    println!("{ad:<34} {:>10.1} us  (en az {:.1}, en cok {:.1})", v[4], v[0], v[8]);
}

#[test]
#[ignore = "elle: hiz olcumu"]
fn hiz() {
    let soz = |ad: &str, f: &dyn Fn(&str)| {
        olc(ad, 5, || SOZLER.iter().for_each(|s| f(s)));
    };
    println!("--- 20 cumlenin toplami ---");
    soz("fold", &|s| drop(black_box(guvenlik::fold(s))));
    soz("sozluk::duzelt", &|s| drop(black_box(crate::sozluk::duzelt(s))));
    soz("hatirla::soz", &|s| drop(black_box(crate::hatirla::soz(s))));
    soz("ogrenilen::soz", &|s| drop(black_box(crate::ogrenilen::soz(s))));
    soz("okunus::duzeltme", &|s| drop(black_box(crate::okunus::duzeltme(s))));
    soz("solidworks::cumle", &|s| drop(black_box(crate::solidworks::cumle(s))));
    soz("okunus::olabilir", &|s| { black_box(crate::okunus::olabilir(s)); });
    soz("aninda::acma_belirsiz", &|s| { black_box(crate::aninda::acma_belirsiz(s)); });
    soz("ekran_soz::olabilir", &|s| { black_box(crate::ekran_soz::olabilir(s)); });
    soz("zamanla::cumle", &|s| drop(black_box(crate::zamanla::cumle(s))));
    soz("calis::bul::niyet", &|s| drop(black_box(crate::calis::bul::niyet(s))));
    soz("dogal::komut", &|s| drop(black_box(crate::dogal::komut(s))));
    soz("aninda::sinifla", &|s| { black_box(crate::aninda::sinifla(s)); });
    soz("mesaj::coz", &|s| drop(black_box(crate::mesaj::coz(s))));
    soz("hazir::coz", &|s| drop(black_box(crate::hazir::coz(s))));
    soz("parser", &|s| drop(black_box(komut::Parser::new().parse(s, 0))));
    soz("karar_ver", &|s| drop(black_box(karar::karar_ver(s))));
    soz("hatirla::bul", &|s| drop(black_box(crate::hatirla::bul(s))));
    soz("onden_acilacak", &|s| { black_box(crate::aninda::onden_acilacak(s)); });
    soz("beceri::eslesenler", &|s| drop(black_box(crate::beceri::eslesenler(s))));
    soz("ogrenilen::istem_bolumu", &|s| drop(black_box(crate::ogrenilen::istem_bolumu(s))));
    println!("--- tek cagri ---");
    olc("Ayarlar::yukle", 20, || drop(black_box(crate::ayarlar::Ayarlar::yukle())));
    olc("okunuslar", 20, || drop(black_box(crate::aninda::okunuslar())));
    let mut n = 0;
    let t = Instant::now();
    black_box(ogeler::uygulama_adlari());
    println!("uygulama_adlari ilk                 {:>10.1} us", t.elapsed().as_secs_f64() * 1e6);
    olc("uygulama_adlari", 5, || n = black_box(ogeler::uygulama_adlari()).len());
    let adlar: Vec<String> = (0..300).map(|i| format!("{} düğmesi {i}", ["Kaydet", "Haberler", "Dosya aç", "Gönder", "Yeni sekme"][i % 5])).collect();
    olc("ekran_soz::coz 300 ad", 1, || drop(black_box(crate::ekran_soz::coz("heberler sekmesine tıkla", &adlar))));
    let kayit = || crate::gecmis::kaydet("model", "haberler sekmesine geç", "Haberler sekmesine geçtim.", Duration::from_secs(1), &[]);
    (0..200).for_each(|_| kayit());
    olc("gecmis::kaydet 200 kayit", 3, kayit);
    olc("ollama_hazir kapali", 1, || assert!(!black_box(crate::api::ollama_hazir(&format!("http://127.0.0.1:{}", 1 + rasgele())))));
    // Dinleyen kapi: sure kisalinca kacirilmamali.
    let en_uzun = (0..300)
        .map(|_| {
            let d = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let t = Instant::now();
            assert!(crate::api::ollama_hazir(&format!("http://{}", d.local_addr().unwrap())));
            t.elapsed()
        })
        .max();
    println!("ollama_hazir acik, 300 denemenin en uzunu {en_uzun:?}");
    println!("model listesi: {} harf", crate::dogal::MODEL_LISTESI.chars().count());
}
fn rasgele() -> u32 {
    use std::sync::atomic::*;
    static N: AtomicU32 = AtomicU32::new(40000);
    N.fetch_add(1, Ordering::SeqCst)
}
