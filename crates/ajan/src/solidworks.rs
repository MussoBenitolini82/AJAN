//! `/ciz <tarif>`: soylenen olculerle SolidWorks'te parca cizer.
//!
//! Tarif sabit, kucuk bir semaya cevrilir (`tarif`), kodda dogrulanir (`parca`), kullanici ozeti
//! onaylarsa SolidWorks COM'dan surulur (`cizim`). Modelden kod ya da makro calistirilmaz.
//! Cizim her zaman yeni belgededir; belge kaydedilmez, kullanicinin belgelerine dokunulmaz.

#[cfg(windows)]
mod cizim;
#[cfg(windows)]
mod com;
mod parca;
mod tarif;

use parca::{beklenen, dogrula, ozet, s, Beklenen, Parca};

const IPTAL: &str = "Çizim iptal edildi.";

/// SolidWorks'ten geri okunanlar (mm, mm3).
#[derive(Debug, Clone)]
struct Sonuc {
    baslik: String,
    hacim: f64,
    alt: [f64; 3],
    ust: [f64; 3],
    merkez: [f64; 2],
    /// Tam tanimlanamayan eskizler.
    gevsek: Vec<String>,
}

/// `sor`: aracsiz dil modeli; `onayla`: ozete evet/hayir; `durum`: ilerleme satiri.
pub fn ciz(
    tarif: &str,
    sor: &dyn Fn(&str) -> Result<String, String>,
    onayla: &dyn Fn(&str) -> bool,
    iptal: &dyn Fn() -> bool,
    durum: &dyn Fn(&str),
) -> Result<String, String> {
    let tarif = tarif.trim();
    if tarif.is_empty() {
        return Err("Ne çizeyim? Ör. /ciz 100x60x10 plaka, köşelerde 4 tane 8 mm delik, kenardan 10 mm, köşeler R5".into());
    }
    let p = tarif::parcaya_cevir(tarif, sor)?;
    dogrula(&p)?;
    if iptal() || !onayla(&ozet(&p)) || iptal() {
        return Err(IPTAL.into());
    }
    #[cfg(windows)]
    return cizim::cizdir(&p, iptal, durum).and_then(|r| rapor(&p, &r));
    #[cfg(not(windows))]
    {
        let _ = durum;
        Err("SolidWorks yalnız Windows'ta çalışır.".into())
    }
}

/// Okunan hacim, kutu ve agirlik merkezi beklenene uyuyor mu; uymayanlarin listesi.
fn farklar(b: &Beklenen, r: &Sonuc) -> Vec<String> {
    let mut o = vec![];
    if !((r.hacim - b.hacim).abs() <= b.hacim * 1e-3) {
        o.push(format!("hacim {} mm³ olmalıydı, {} mm³ çıktı", s(b.hacim), s(r.hacim)));
    }
    let boy = |a: &[f64; 3], u: &[f64; 3]| [u[0] - a[0], u[1] - a[1], u[2] - a[2]];
    let kutu = |k: [f64; 3]| k.map(s).join("×");
    let tol = |i: usize| ((b.ust[i] - b.alt[i]) * 1e-3).max(1e-3);
    if (0..3).any(|i| !((r.alt[i] - b.alt[i]).abs() <= tol(i) && (r.ust[i] - b.ust[i]).abs() <= tol(i))) {
        o.push(format!("dış ölçü {} mm olmalıydı, {} mm çıktı", kutu(boy(&b.alt, &b.ust)), kutu(boy(&r.alt, &r.ust))));
    }
    if b.merkez.is_some_and(|m| (0..2).any(|i| !((r.merkez[i] - m[i]).abs() <= tol(i)))) {
        o.push("ağırlık merkezi tutmuyor (delik ya da cep konumu yanlış)".into());
    }
    o
}

fn rapor(p: &Parca, r: &Sonuc) -> Result<String, String> {
    let fark = farklar(&beklenen(p), r);
    if !fark.is_empty() {
        return Err(format!(
            "Çizim tarife uymadı: {}. \"{}\" incelemen için açık duruyor, kaydedilmedi.",
            fark.join("; "),
            r.baslik
        ));
    }
    let hacim = if r.hacim >= 1000.0 {
        format!("{} cm³", s((r.hacim / 10.0).round() / 100.0))
    } else {
        format!("{} mm³", s(r.hacim))
    };
    let mut m = format!("Çizildi: {}. Hacim {hacim}, ölçüler doğrulandı. \"{}\" SolidWorks'te açık, kaydedilmedi.", ozet(p), r.baslik);
    if !r.gevsek.is_empty() {
        m.push_str(&format!(" Tam tanımlı olmayan eskiz: {}.", r.gevsek.join(", ")));
    }
    Ok(m)
}

#[cfg(test)]
mod testler {
    use super::parca::*;
    use super::*;
    use std::f64::consts::PI;

    fn oku(j: &str) -> Parca {
        json_oku(j).unwrap_or_else(|e| panic!("{j}: {e:?}"))
    }

    fn hata(j: &str) -> String {
        dogrula(&oku(j)).expect_err(j)
    }

    fn yakin(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-6 * b.abs().max(1.0), "{a} != {b}");
    }

    fn red(_: &str) -> Result<String, String> {
        panic!("model cagrilmamali")
    }

    #[test]
    fn onay_reddedilirse_cizmez() {
        let gorulen = std::cell::RefCell::new(String::new());
        let onay = |o: &str| {
            *gorulen.borrow_mut() = o.to_string();
            false
        };
        let r = ciz(
            "100x60x10 plaka, köşelerde 4 tane 8 mm delik, kenardan 10 mm, köşeler R5",
            &red,
            &onay,
            &|| false,
            &|_| panic!("cizim baslamamali"),
        );
        assert_eq!(r.unwrap_err(), IPTAL);
        assert_eq!(
            *gorulen.borrow(),
            "100×60×10 mm plaka; 4 delik Ø8 boydan, köşelerde, kenarlardan 10 mm; köşeler R5"
        );
        // Sigmayan parca onaya bile gelmez.
        let r = ciz("10x10x10 plaka, ortada 20 mm delik", &red, &|_| panic!(), &|| false, &|_| {});
        assert!(r.unwrap_err().contains("sığmıyor"));
        assert!(ciz("  ", &red, &|_| panic!(), &|| false, &|_| {}).unwrap_err().contains("/ciz"));
    }

    /// Gercek Claude tarifi semaya cevirir; onay reddedilir, SolidWorks acilmaz.
    #[test]
    #[ignore]
    fn canli_tarifler() {
        for t in [
            "80'e 50 blok, yüksekliği 20. Ortasına 40x20 8 derinliğinde cep aç, üst kenarlara 1 mm pah",
            "flanş: dış çap 120, ortası 40 delik, kalınlık 12, 90 mm çap üzerinde 6 tane 9 luk delik",
            "kademeli mil: 20 çap 30 boy, sonra 35 çap 50 boy, sonra 25 çap 20 boy",
            "100x60x10 plaka, sol alt köşeden 20 ye 15 uzaklıkta 6 mm delik",
            "bir plaka çiz, 100x60",
            "100x60x10 plaka ortasına M8 diş aç",
        ] {
            let b = std::time::Instant::now();
            let o = std::cell::RefCell::new(String::new());
            let r = ciz(t, &|i| crate::model::claude_duz_sor("sonnet", i, &|| false), &|x| { *o.borrow_mut() = x.into(); false }, &|| false, &|_| {});
            println!("{t}\n   {:?} özet: {}\n   {}", b.elapsed(), o.borrow(), r.unwrap_err());
        }
    }

    #[test]
    fn dogrulama() {
        let plaka = |ek: &str| format!(r#"{{"govde":{{"tip":"plaka","en":100,"boy":60,"kalinlik":10}}{ek}}}"#);
        assert!(hata(r#"{"govde":{"tip":"silindir","cap":-4,"boy":5}}"#).contains("çap -4 mm"));
        assert!(hata(r#"{"govde":{"tip":"silindir","cap":4,"boy":5001}}"#).contains("5000"));
        assert!(hata(r#"{"govde":{"tip":"boru","dis_cap":20,"ic_cap":20,"boy":5}}"#).contains("iç çap"));
        assert!(hata(r#"{"govde":{"tip":"boru","dis_cap":20,"et":10,"boy":5}}"#).contains("iç çap"));
        assert!(hata(r#"{"govde":{"tip":"l_profil","yatay":20,"dikey":20,"et":20,"boy":5}}"#).contains("et kalınlığı"));
        assert!(hata(r#"{"govde":{"tip":"mil","kademeler":[]}}"#).contains("kademe"));
        assert!(hata(r#"{"govde":{"tip":"mil","kademeler":[{"cap":20,"boy":5},{"cap":20,"boy":5}]}}"#).contains("aynı"));
        assert!(hata(&plaka(r#","kose_radyus":30"#)).contains("R30"));
        let delik = |d: &str| hata(&plaka(&format!(r#","delikler":[{d}]"#)));
        assert!(delik(r#"{"cap":8,"derinlik":"boydan","yer":{"tip":"kose","kenardan":4}}"#).contains("sığmıyor"));
        assert!(delik(r#"{"cap":8,"derinlik":"boydan","yer":{"tip":"noktalar","noktalar":[[47,0]]}}"#).contains("sığmıyor"));
        assert!(delik(r#"{"cap":8,"derinlik":"boydan","yer":{"tip":"noktalar","noktalar":[[0,0],[7,0]]}}"#).contains("çakışıyor"));
        assert!(delik(r#"{"cap":8,"derinlik":"boydan","yer":{"tip":"daire","cap":30,"adet":12}}"#).contains("çakışıyor"));
        assert!(delik(r#"{"cap":8,"derinlik":10,"yer":{"tip":"merkez"}}"#).contains("Kör delik"));
        assert!(delik(r#"{"cap":8,"derinlik":"yarisi","yer":{"tip":"merkez"}}"#).contains("boydan"));
        // Yuvarlatilmis kose delige yer birakmaz.
        assert!(hata(&plaka(r#","kose_radyus":25,"delikler":[{"cap":8,"derinlik":"boydan","yer":{"tip":"kose","kenardan":5}}]"#))
            .contains("sığmıyor"));
        assert!(hata(&plaka(r#","cepler":[{"en":20,"boy":20,"derinlik":10}]"#)).contains("Cep derinliği"));
        assert!(hata(&plaka(r#","cepler":[{"en":20,"boy":20,"derinlik":5,"x":45}]"#)).contains("taşıyor"));
        assert!(hata(&plaka(r#","cepler":[{"en":20,"boy":20,"derinlik":5},{"en":20,"boy":20,"derinlik":5,"x":10}]"#)).contains("çakış"));
        assert!(hata(&plaka(r#","kenar":{"tip":"pah","olcu":5,"hangi":"tum"}"#)).contains("sığmıyor"));
        assert!(hata(&plaka(r#","kose_radyus":3,"kenar":{"tip":"pah","olcu":3,"hangi":"ust"}"#)).contains("radyüs"));
        // Boydan boya kanal ve cep icindeki boydan delik gecerli.
        dogrula(&oku(&plaka(
            r#","cepler":[{"en":100,"boy":20,"derinlik":5}],"delikler":[{"cap":8,"derinlik":"boydan","yer":{"tip":"merkez"}}]"#,
        )))
        .unwrap();
    }

    #[test]
    fn beklenen_hacim() {
        let h = |j: &str| {
            let p = oku(j);
            dogrula(&p).unwrap();
            beklenen(&p)
        };
        let b = h(r#"{"govde":{"tip":"plaka","en":100,"boy":60,"kalinlik":10},"kose_radyus":5,
            "delikler":[{"cap":8,"derinlik":"boydan","yer":{"tip":"kose","kenardan":10}}]}"#);
        yakin(b.hacim, 60000.0 - (4.0 - PI) * 250.0 - 4.0 * PI * 160.0);
        assert_eq!((b.alt, b.ust), ([-50.0, -30.0, 0.0], [50.0, 30.0, 10.0]));
        assert!(b.merkez.unwrap().iter().all(|m| m.abs() < 1e-9));
        yakin(h(r#"{"govde":{"tip":"boru","dis_cap":40,"et":5,"boy":60}}"#).hacim, PI * (400.0 - 225.0) * 60.0);
        let b = h(r#"{"govde":{"tip":"l_profil","yatay":50,"dikey":30,"et":5,"boy":100}}"#);
        yakin(b.hacim, 37500.0);
        let b = h(r#"{"govde":{"tip":"mil","kademeler":[{"cap":20,"boy":30},{"cap":30,"boy":50}]}}"#);
        yakin(b.hacim, PI * (100.0 * 30.0 + 225.0 * 50.0));
        assert_eq!((b.alt, b.ust), ([0.0, -15.0, -15.0], [80.0, 15.0, 15.0]));
        // Cep + icinde boydan delik: delik cep tabanindan sayilir, merkez cebin tersine kayar.
        let b = h(r#"{"govde":{"tip":"plaka","en":100,"boy":60,"kalinlik":10},"cepler":[{"en":20,"boy":20,"derinlik":4,"x":20}],
            "delikler":[{"cap":10,"derinlik":"boydan","yer":{"tip":"noktalar","noktalar":[[20,0]]}}]}"#);
        yakin(b.hacim, 60000.0 - 1600.0 - PI * 25.0 * 6.0);
        assert!(b.merkez.unwrap()[0] < 0.0);
    }

    #[test]
    fn beklenen_pah_ve_yuvarlama() {
        let h = |g: &str, k: &str| {
            let p = oku(&format!(r#"{{"govde":{g},"kenar":{k}}}"#));
            dogrula(&p).unwrap();
            beklenen(&p).hacim
        };
        let sil = r#"{"tip":"silindir","cap":20,"boy":30}"#;
        // Iki kesik koni.
        let koni = PI * 2.0 / 3.0 * (100.0 + 80.0 + 64.0);
        yakin(h(sil, r#"{"tip":"pah","olcu":2,"hangi":"uclar"}"#), PI * 100.0 * 26.0 + 2.0 * koni);
        // Neredeyse tam yuvarlanan silindir ucu yarim kureye yaklasir.
        let v = h(sil, r#"{"tip":"yuvarlama","olcu":9.99,"hangi":"ust"}"#);
        let tam = PI * 100.0 * 20.0 + 2.0 / 3.0 * PI * 1000.0;
        assert!((v - tam).abs() < tam * 1e-3, "{v} {tam}");
        // Pahli ust kenar: kesik piramit.
        let v = h(r#"{"tip":"plaka","en":40,"boy":30,"kalinlik":10}"#, r#"{"tip":"pah","olcu":2,"hangi":"ust"}"#);
        yakin(v, 40.0 * 30.0 * 8.0 + 2.0 / 6.0 * (1200.0 + 4.0 * 38.0 * 28.0 + 36.0 * 26.0));
        // Tum kenarlar: kup neredeyse kureye iner.
        let v = h(r#"{"tip":"plaka","en":20,"boy":20,"kalinlik":20}"#, r#"{"tip":"yuvarlama","olcu":9.99,"hangi":"tum"}"#);
        assert!((v - 4.0 / 3.0 * PI * 1000.0).abs() < 20.0, "{v}");
        // R5 plaka + her yerde R5: ayni sekil iki yoldan.
        let p = oku(r#"{"govde":{"tip":"plaka","en":50,"boy":40,"kalinlik":20},"kose_radyus":5,
            "kenar":{"tip":"yuvarlama","olcu":5,"hangi":"tum"}}"#);
        yakin(beklenen(&p).hacim, h(r#"{"tip":"plaka","en":50,"boy":40,"kalinlik":20}"#, r#"{"tip":"yuvarlama","olcu":5,"hangi":"tum"}"#));
    }

    #[test]
    fn tutmayan_cizim_basari_sayilmaz() {
        let p = oku(r#"{"govde":{"tip":"plaka","en":100,"boy":60,"kalinlik":10}}"#);
        let mut r = Sonuc {
            baslik: "Parça1".into(),
            hacim: 60030.0,
            alt: [-50.0, -30.0, 0.0],
            ust: [50.0, 30.0, 10.0],
            merkez: [0.0, 0.0],
            gevsek: vec![],
        };
        let m = rapor(&p, &r).unwrap();
        assert!(m.contains("60,03 cm³") && m.contains("kaydedilmedi"), "{m}");
        r.gevsek.push("Eskiz1".into());
        assert!(rapor(&p, &r).unwrap().contains("Tam tanımlı olmayan eskiz: Eskiz1"));
        r.hacim = 60100.0;
        assert!(rapor(&p, &r).unwrap_err().contains("hacim 60000 mm³ olmalıydı"));
        r.hacim = f64::NAN;
        assert!(rapor(&p, &r).is_err());
        r.hacim = 60000.0;
        r.ust[2] = 11.0;
        assert!(rapor(&p, &r).unwrap_err().contains("100×60×11"));
        r.ust[2] = 10.0;
        r.merkez[0] = 1.0;
        assert!(rapor(&p, &r).unwrap_err().contains("ağırlık merkezi"));
    }
}
