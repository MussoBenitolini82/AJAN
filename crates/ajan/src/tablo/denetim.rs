//! Okunan sayilar tablodaki toplamlarla uyusuyor mu? Yanlis okunan rakami yakalamanin model
//! gerektirmeyen yolu budur. Kurali anlasilmayan toplam icin uyari verilmez.
use super::xlsx::{sutun_adi, Hucre, Sayfa};
use guvenlik::fold;

#[derive(Default, Debug)]
pub struct Sonuc {
    /// Tutan toplam sayisi.
    pub tutan: usize,
    pub uyarilar: Vec<String>,
}

fn metin(h: &Hucre) -> String {
    if let Hucre::Metin(m) = h { fold(m) } else { String::new() }
}

fn sayi(h: &Hucre) -> Option<f64> {
    if let Hucre::Sayi(s) = h { Some(s.deger()) } else { None }
}

/// "Toplam İskonto", "KDV Toplamı" tek kalemdir; "KDV Dahil Toplam" gercek toplamdir.
fn ara_kalem(f: &str) -> bool {
    let var = |a: &[&str]| f.split(|c: char| !c.is_alphanumeric()).any(|k| a.iter().any(|x| k.starts_with(x)));
    var(&["iskonto", "indirim", "kdv", "otv", "tevkifat", "stopaj"]) && !var(&["dahil", "haric", "genel"])
}

fn toplam_etiketi(f: &str) -> bool {
    let f = f.trim_end_matches([':', ' ', '.']);
    if ara_kalem(f) {
        return false;
    }
    ["toplam", "genel toplam", "ara toplam", "total", "grand total", "subtotal", "yekun", "odenecek", "vergiler dahil"].iter().any(|t| f.starts_with(t))
        || f.ends_with(" toplam") || f.ends_with(" toplami")
}

fn goster(x: f64) -> String {
    let s = format!("{:.2}", x.abs());
    let (t, k) = s.split_once('.').unwrap_or((&s, "00"));
    let mut o = String::new();
    for (i, c) in t.chars().enumerate() {
        if i > 0 && (t.len() - i) % 3 == 0 {
            o.push('.');
        }
        o.push(c);
    }
    format!("{}{o}{}", if x < 0.0 { "-" } else { "" }, if k == "00" { String::new() } else { format!(",{k}") })
}

/// Yuvarlanmis satirlarin birikebilecek farki.
fn yakin(a: f64, b: f64, n: usize) -> bool {
    (a - b).abs() <= 0.011 + 0.005 * n as f64
}

pub fn denetle(s: &Sayfa) -> Sonuc {
    let mut o = Sonuc::default();
    let bas: Vec<String> = s.basliklar.iter().map(metin).collect();
    // "Alan | Değer" listesinde ustteki sayilar toplanacak kalemler degildir.
    if bas.len() == 2 && matches!(bas[1].as_str(), "deger" | "degeri" | "bilgi" | "value") {
        return o;
    }
    let ust = !s.basliklar.is_empty() as usize;
    satir_toplamlari(s, &bas, ust, &mut o);
    sutun_toplami(s, &bas, ust, &mut o);
    o
}

fn satir_toplamlari(s: &Sayfa, bas: &[String], ust: usize, o: &mut Sonuc) {
    let en = s.satirlar.iter().map(Vec::len).max().unwrap_or(0);
    let etiketli = |r: &[Hucre]| r.iter().map(metin).any(|m| toplam_etiketi(&m));
    for c in 0..en {
        // Birim fiyat, oran ve tarih gibi sutunlar toplanmaz.
        if bas.get(c).is_some_and(|b| b.contains('%') || b.split(|x: char| !x.is_alphanumeric()).any(|x| matches!(x, "birim" | "oran" | "orani" | "ortalama" | "no" | "sira" | "yil"))) {
            continue;
        }
        // hepsi: toplam olmayan butun satirlar; oba: son toplamdan beri; aralar: ara toplamlar.
        let (mut hepsi, mut oba, mut aralar) = (0.0, 0.0, 0.0);
        let (mut n, mut eksik) = (0, false);
        for (i, r) in s.satirlar.iter().enumerate() {
            let h = r.get(c);
            if etiketli(r) {
                let Some(t) = h.and_then(sayi) else { continue };
                if n >= 2 && !eksik {
                    if [hepsi, oba, aralar].iter().any(|x| yakin(*x, t, n)) {
                        o.tutan += 1;
                    } else {
                        o.uyarilar.push(format!(
                            "{}{} toplamı {} yazıyor ama üstündeki sayılar {} ediyor",
                            sutun_adi(c), i + 1 + ust, goster(t), goster(hepsi)
                        ));
                    }
                }
                aralar += t;
                oba = 0.0;
                continue;
            }
            match h {
                Some(Hucre::Sayi(x)) => {
                    let indirim = r.iter().map(metin).any(|m| {
                        m.starts_with("iskonto") || m.starts_with("indirim") || m.contains("toplam") && ara_kalem(&m) && (m.contains("iskonto") || m.contains("indirim"))
                    });
                    let x = if indirim { -x.deger().abs() } else { x.deger() };
                    hepsi += x;
                    oba += x;
                    n += 1;
                }
                // Sayiya donmeyen ya da okunamayan hucre varsa toplam denetlenemez.
                Some(Hucre::Okunamadi) => eksik = true,
                Some(Hucre::Metin(m)) if m.chars().any(|k| k.is_ascii_digit()) => eksik = true,
                _ => {}
            }
        }
    }
}

/// Son sutun "Toplam"/"Tutar" ise satirlarin cogunda tutan kurali bulur, uymayan satirlari soyler.
fn sutun_toplami(s: &Sayfa, bas: &[String], ust: usize, o: &mut Sonuc) {
    let Some(c) = bas.iter().rposition(|b| ["toplam", "tutar", "total", "amount"].iter().any(|t| b.split(' ').any(|x| x.starts_with(t)))) else {
        return;
    };
    let aday: Vec<(usize, Vec<f64>, f64)> = s.satirlar.iter().enumerate().filter_map(|(i, r)| {
        let t = r.get(c).and_then(sayi)?;
        let sayilar: Vec<f64> = r[..c].iter().filter_map(sayi).collect();
        let etiketli = r.iter().map(metin).any(|m| toplam_etiketi(&m));
        (sayilar.len() >= 2 && !etiketli && !r.contains(&Hucre::Okunamadi)).then_some((i, sayilar, t))
    }).collect();
    if aday.len() < 3 {
        return;
    }
    let toplam = |v: &[f64]| vec![v.iter().sum::<f64>()];
    let carpim = |v: &[f64]| {
        let mut p = Vec::new();
        for i in 0..v.len() {
            for j in i + 1..v.len() {
                p.push(v[i] * v[j]);
            }
        }
        p
    };
    // Toplamda her kalemin yuvarlamasi birikir, carpimda tek yuvarlama vardir.
    let kurallar: [(&dyn Fn(&[f64]) -> Vec<f64>, bool); 2] = [(&toplam, true), (&carpim, false)];
    let en_iyi = kurallar.iter().map(|(k, birikir)| {
        aday.iter().filter(|(_, v, t)| !k(v).iter().any(|x| yakin(*x, *t, if *birikir { v.len() } else { 1 }))).map(|a| a.0).collect::<Vec<_>>()
    }).min_by_key(Vec::len).unwrap_or_default();
    if en_iyi.len() * 4 > aday.len() {
        return;
    }
    o.tutan += aday.len() - en_iyi.len();
    for i in en_iyi {
        o.uyarilar.push(format!("{}{} hücresi satırındaki öbür sayılarla uyuşmuyor", sutun_adi(c), i + 1 + ust));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tablo::sayi::{oku, Ipucu, Okunus, Ondalik};

    fn sayfa(bas: &[&str], satirlar: &[&[&str]]) -> Sayfa {
        let h = |m: &&str| match (*m, oku(m, Some(Ondalik::Virgul), Ipucu::Yok)) {
            ("?", _) => Hucre::Okunamadi,
            (_, Okunus::Sayi(s)) => Hucre::Sayi(s),
            _ => Hucre::Metin(m.to_string()),
        };
        Sayfa { ad: String::new(), basliklar: bas.iter().map(|b| Hucre::Metin(b.to_string())).collect(), satirlar: satirlar.iter().map(|r| r.iter().map(h).collect()).collect() }
    }

    #[test]
    fn fatura_toplamlari() {
        let bas = ["Ürün", "Miktar", "Birim Fiyat", "Tutar"];
        let mut f: Vec<&[&str]> = vec![
            &["Vida", "10", "2,50", "25,00"], &["Somun", "4", "1,25", "5,00"], &["Pul", "100", "0,10", "10,00"],
            &["", "", "Ara Toplam", "40,00"], &["", "", "KDV %20", "8,00"], &["", "", "Genel Toplam", "48,00"],
        ];
        let d = denetle(&sayfa(&bas, &f));
        assert!(d.uyarilar.is_empty(), "{d:?}");
        assert_eq!(d.tutan, 5);
        f[1] = &["Somun", "4", "1,25", "6,00"];
        assert!(denetle(&sayfa(&bas, &f)).uyarilar.iter().any(|u| u.starts_with("D5 toplamı 40 yazıyor ama üstündeki sayılar 41")));
        f[1] = &["Somun", "4", "1,25", "?"];
        assert!(denetle(&sayfa(&bas, &f)).uyarilar.is_empty(), "eksik sayiyla uyari verilmez");
        f[1] = &["Somun", "4", "1,25", "5,00"];
        f[4] = &["", "", "İskonto", "8,00"];
        f[5] = &["", "", "Genel Toplam", "32,00"];
        assert!(denetle(&sayfa(&bas, &f)).uyarilar.is_empty());
    }

    #[test]
    fn toplam_iskonto_ve_kdv_toplami_kalemdir() {
        let bas = ["Ürün", "Tutar"];
        let d = denetle(&sayfa(&bas, &[&["A", "100"], &["B", "300"], &["Toplam İskonto", "50"], &["Genel Toplam", "350"]]));
        assert!(d.uyarilar.is_empty() && d.tutan == 1, "{d:?}");
        let mut f: Vec<&[&str]> = vec![&["A", "100"], &["B", "300"], &["Ara Toplam", "400"], &["KDV Toplamı", "80"], &["KDV Dahil Toplam", "480"]];
        let d = denetle(&sayfa(&bas, &f));
        assert!(d.uyarilar.is_empty() && d.tutan == 2, "{d:?}");
        f[4] = &["KDV Dahil Toplam", "490"];
        assert_eq!(denetle(&sayfa(&bas, &f)).uyarilar.len(), 1);
    }

    #[test]
    fn satir_toplami_cogunluga_gore() {
        let bas = ["Ad", "Ocak", "Şubat", "Toplam"];
        let mut t: Vec<&[&str]> = vec![&["A", "1", "2", "3"], &["B", "4", "5", "9"], &["C", "7", "1", "8"], &["D", "2", "2", "4"], &["E", "3", "3", "7"]];
        assert_eq!(denetle(&sayfa(&bas, &t)).uyarilar, ["D6 hücresi satırındaki öbür sayılarla uyuşmuyor"]);
        t[0] = &["A", "1", "2", "30"];
        t[1] = &["B", "4", "5", "90"];
        assert!(denetle(&sayfa(&bas, &t)).uyarilar.is_empty(), "kural bilinmiyorsa susar");
    }

    #[test]
    fn alan_deger_listesi_ve_birim_fiyat_toplanmaz() {
        let d = denetle(&sayfa(&["Alan", "Değer"], &[&["Vade", "30"], &["Sayfa", "2"], &["Genel toplam", "500"]]));
        assert!(d.uyarilar.is_empty());
        let d = denetle(&sayfa(&["Alan", "Değeri"], &[&["Vade", "30"], &["Sayfa", "2"], &["Genel toplam", "500"]]));
        assert!(d.uyarilar.is_empty());
        let d = denetle(&sayfa(&["Ürün", "Birim Fiyat"], &[&["a", "3"], &["b", "2"], &["Toplam", "500"]]));
        assert!(d.uyarilar.is_empty());
        assert_eq!(goster(-1234567.5), "-1.234.567,50");
    }
}
