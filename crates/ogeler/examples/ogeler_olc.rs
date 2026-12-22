//! windows() ve list() sureleri; `ogeler_olc whatsapp` one getirmeden o uygulamayi olcer. Yalniz sayi ve sure yazar; ad, baslik, deger yazmaz.
use ogeler::{UiaElements, WinDesktop};
use ortak::{Desktop, Elements};
use std::time::{Duration, Instant};

fn yaz(ad: &str, mut v: Vec<f64>) {
    v.sort_by(f64::total_cmp);
    if v.is_empty() {
        println!("{ad}: olcum yok");
        return;
    }
    let p = |o: f64| v[((v.len() - 1) as f64 * o).round() as usize];
    println!("{ad}: p50={:.1} ms p95={:.1} ms n={}", p(0.5), p(0.95), v.len());
}

fn main() {
    let (d, u) = (WinDesktop::new(), UiaElements::new());
    let mut sayi = 0;
    let sureler = (0..50)
        .map(|_| {
            let t = Instant::now();
            sayi = d.windows().map_or(0, |v| v.len());
            t.elapsed().as_secs_f64() * 1e3
        })
        .collect();
    yaz("windows()", sureler);
    println!("pencere sayisi: {sayi}");

    let hedef = match std::env::args().nth(1) {
        Some(exe) => d.windows().ok().and_then(|v| v.into_iter().find(|w| w.exe.contains(&exe))),
        None => d.foreground().ok().flatten(),
    };
    let Some(w) = hedef else {
        println!("olculecek pencere yok");
        return;
    };
    // Motorun izledigi sira: kisa deneme, olmazsa uzun; sonra yine kisa.
    for ms in [250, 1000, 250] {
        let t = Instant::now();
        let r = u.list(&w, 150, Duration::from_millis(ms));
        let sonuc = r.map_or_else(|e| format!("{e}"), |v| format!("{} oge", v.len()));
        println!("list({ms} ms): {sonuc}, {:.0} ms", t.elapsed().as_secs_f64() * 1e3);
    }
    let bas = Instant::now();
    let (mut sureler, mut hata, mut oge, mut son) = (Vec::new(), 0, 0, None);
    while sureler.len() + hata < 40 && bas.elapsed() < Duration::from_secs(8) {
        let t = Instant::now();
        match u.list(&w, 150, Duration::from_secs(2)) {
            Ok(v) => {
                let ms = t.elapsed().as_secs_f64() * 1e3;
                if sureler.is_empty() {
                    println!("list() ilk cagri: {ms:.1} ms");
                }
                sureler.push(ms);
                oge = v.len();
                son = v.into_iter().next();
            }
            Err(_) => hata += 1,
        }
    }
    yaz("list(150)", sureler);
    println!("oge sayisi: {oge}, hata: {hata}");
    if let Some(o) = son {
        let mut basarili = 0;
        let sureler = (0..20)
            .map(|_| {
                let t = Instant::now();
                basarili += u.refind(&o).is_ok() as u32;
                t.elapsed().as_secs_f64() * 1e3
            })
            .collect();
        yaz("refind()", sureler);
        println!("refind basarili: {basarili}/20");
    }
}
