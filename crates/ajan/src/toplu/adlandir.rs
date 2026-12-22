//! Toplu yeniden adlandırma planı ve fotoğraf çekim tarihi (EXIF).
use super::gezgin::{yerel_an, An};
use super::kaynak::Dosya;
use crate::araclar::kucuk_yol;
use std::collections::HashSet;
use std::io::Read;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq)]
pub enum Kural {
    Tarih,
    Sira(String),
    Degistir(String, String),
    Buyuk,
    Kucuk,
}

#[derive(Debug, Default)]
pub struct Plan {
    /// (dosya, yeni ad)
    pub adlar: Vec<(Dosya, String)>,
    pub atlanan: Vec<String>,
    /// Çekim tarihi olmadığı için değişiklik tarihi kullanılanlar.
    pub tarihsiz: usize,
}

/// `dosyalar` aynı klasörden ve sıralıdır.
pub fn planla(klasor: &Path, dosyalar: Vec<Dosya>, kural: &Kural, iptal: &dyn Fn() -> bool) -> Result<Plan, String> {
    match kural {
        Kural::Sira(m) | Kural::Degistir(_, m) => {
            if let Some(c) = m.chars().find(|c| gecersiz_harf(*c)) {
                return Err(format!("Dosya adında `{c}` kullanılamaz."));
            }
        }
        _ => {}
    }
    if matches!(kural, Kural::Degistir(e, _) if e.is_empty()) {
        return Err("Değişecek metin boş olamaz.".into());
    }
    let mut p = Plan::default();
    let mut adaylar: Vec<(Dosya, String)> = vec![];
    let hane = dosyalar.len().to_string().len().max(2);
    let mut tarihler: Vec<(Option<An>, Dosya)> = vec![];
    for (i, d) in dosyalar.into_iter().enumerate() {
        if iptal() {
            return Err("Durduruldu; hiçbir dosyaya dokunulmadı.".into());
        }
        let kok = d.yol.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
        let yeni = match kural {
            Kural::Tarih => {
                let cekim = cekim_ani(&d.yol);
                p.tarihsiz += cekim.is_none() as usize;
                tarihler.push((cekim.or_else(|| yerel_an(d.degisim)), d));
                continue;
            }
            Kural::Sira(onek) => {
                let ara = if onek.is_empty() || onek.ends_with([' ', '-', '_', '.', '(']) { "" } else { " " };
                format!("{onek}{ara}{:0hane$}", i + 1)
            }
            Kural::Degistir(e, y) => kok.replace(e.as_str(), y),
            Kural::Buyuk => harf(kok, true),
            Kural::Kucuk => harf(kok, false),
        };
        adaylar.push((d, yeni));
    }
    // Aynı saniyede çekilenlerde (2) hep sonrakine düşsün.
    tarihler.sort_by_key(|t| t.0);
    for (an, d) in tarihler {
        match an {
            Some((y, a, g, s, dk, sn)) => adaylar.push((d, format!("{y:04}-{a:02}-{g:02} {s:02}.{dk:02}.{sn:02}"))),
            None => p.atlanan.push(format!("`{}` tarihi okunamadı.", d.ad())),
        }
    }
    let benzersiz = matches!(kural, Kural::Tarih | Kural::Sira(_));
    dagit(klasor, adaylar, benzersiz, &mut p)?;
    Ok(p)
}

/// Çakışmaları çözer: `benzersiz` ise " (2)" eklenir, değilse sonraki dosya atlanır.
fn dagit(klasor: &Path, adaylar: Vec<(Dosya, String)>, benzersiz: bool, p: &mut Plan) -> Result<(), String> {
    let mut adaylar: Vec<(Dosya, String, String)> = adaylar.into_iter().map(|(d, y)| {
        let uz = d.yol.extension().and_then(|u| u.to_str()).map(|u| format!(".{u}")).unwrap_or_default();
        (d, y, uz)
    }).collect();
    adaylar.retain(|(d, y, uz)| {
        if format!("{y}{uz}") == d.ad() {
            return false;
        }
        match ad_gecerli(y, uz) {
            Ok(()) => true,
            Err(n) => {
                p.atlanan.push(format!("`{}`: {n}", d.ad()));
                false
            }
        }
    });
    let kisa = |ad: &str| kucuk_yol(Path::new(ad));
    let mut hepsi: HashSet<PathBuf> = HashSet::new();
    for g in std::fs::read_dir(klasor).map_err(|e| format!("Klasör okunamadı: {e}"))?.flatten() {
        hepsi.insert(kisa(&g.file_name().to_string_lossy()));
    }
    // Atlanan dosya eski adını tutmaya devam eder; bu başkasının yerini kapatabilir, o yüzden baştan bakılır.
    loop {
        let ayrilan: HashSet<PathBuf> = adaylar.iter().map(|a| kisa(a.0.ad())).collect();
        let mut dolu: HashSet<PathBuf> = hepsi.difference(&ayrilan).cloned().collect();
        let mut secilen = vec![];
        let mut atilan = None;
        for (i, (_, y, uz)) in adaylar.iter().enumerate() {
            let mut ad = format!("{y}{uz}");
            let mut n = 2;
            while benzersiz && dolu.contains(&kisa(&ad)) {
                ad = format!("{y} ({n}){uz}");
                n += 1;
            }
            if !dolu.insert(kisa(&ad)) {
                atilan = Some((i, ad));
                break;
            }
            secilen.push(ad);
        }
        if let Some((i, ad)) = atilan {
            let d = adaylar.remove(i).0;
            p.atlanan.push(format!("`{}`: `{ad}` adı zaten var.", d.ad()));
            continue;
        }
        p.adlar = adaylar.into_iter().map(|a| a.0).zip(secilen).filter(|(d, y)| d.ad() != y).collect();
        return Ok(());
    }
}

fn gecersiz_harf(c: char) -> bool {
    c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
}

/// Windows'un kabul etmediği ya da açılamayan dosya doğuran adlar.
pub fn ad_gecerli(kok: &str, uzanti: &str) -> Result<(), String> {
    let ad = format!("{kok}{uzanti}");
    if kok.trim().is_empty() {
        return Err("ad boş kalıyor".into());
    }
    if let Some(c) = ad.chars().find(|c| gecersiz_harf(*c)) {
        return Err(format!("adda `{c}` olamaz"));
    }
    if ad.ends_with(['.', ' ']) || ad.starts_with(' ') {
        return Err("ad boşlukla başlayamaz, nokta ya da boşlukla bitemez".into());
    }
    if ad.starts_with('.') || ad.starts_with('~') {
        return Err("ad `.` ya da `~` ile başlayamaz".into());
    }
    if ad.encode_utf16().count() > 240 {
        return Err("ad çok uzun".into());
    }
    let ilk = ad.split('.').next().unwrap_or("").trim_end().to_uppercase();
    let ayrilmis = matches!(ilk.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
        || ["COM", "LPT"].iter().any(|k| {
            ilk.strip_prefix(k).is_some_and(|r| {
                let mut c = r.chars();
                matches!((c.next(), c.next()), (Some('0'..='9' | '¹' | '²' | '³'), None))
            })
        });
    if ayrilmis {
        return Err(format!("`{ilk}` Windows'a ayrılmış bir ad"));
    }
    Ok(())
}

/// Türkçe harfli adda i/İ ve ı/I, öbürlerinde i/I ("IMG" -> "img").
fn harf(s: &str, buyuk: bool) -> String {
    let turkce = s.chars().any(|c| "çğışöüÇĞİŞÖÜ".contains(c));
    s.chars().flat_map(|c| -> Vec<char> {
        match (c, buyuk) {
            ('i', true) if turkce => vec!['İ'],
            ('I', false) if turkce => vec!['ı'],
            ('İ', false) => vec!['i'],
            // "ß" gibi harfler ikiye bölünür; olduğu gibi kalsın.
            (c, true) => Some(c.to_uppercase().collect::<Vec<_>>()).filter(|v| v.len() == 1).unwrap_or(vec![c]),
            (c, false) => Some(c.to_lowercase().collect::<Vec<_>>()).filter(|v| v.len() == 1).unwrap_or(vec![c]),
        }
    }).collect()
}

/// EXIF DateTimeOriginal (fotoğraf makinesinin yerel saati).
pub fn cekim_ani(yol: &Path) -> Option<An> {
    let u = yol.extension()?.to_str()?.to_ascii_lowercase();
    let sinir = match u.as_str() {
        "jpg" | "jpeg" | "jfif" => 256 * 1024,
        "heic" | "heif" | "webp" => 1024 * 1024,
        _ => return None,
    };
    let mut b = Vec::new();
    std::fs::File::open(yol).ok()?.take(sinir).read_to_end(&mut b).ok()?;
    let tiff = match exif_bolumu(&b) {
        Some((x, y)) => b.get(x + 10..y)?,
        None if b.starts_with(&[0xFF, 0xD8]) => return None,
        // HEIC ve WebP'de aynı veri kutuların içindedir; işaretinden bulunur.
        None => {
            let i = b.windows(10).position(|w| w.starts_with(b"Exif\0\0") && matches!(&w[6..], b"II*\0" | b"MM\0*"))?;
            &b[i + 6..]
        }
    };
    exif_tarihi(tiff)
}

/// JPEG'deki EXIF APP1 bölümünün [baş, son) aralığı; baş 0xFF işaretidir.
pub fn exif_bolumu(b: &[u8]) -> Option<(usize, usize)> {
    if !b.starts_with(&[0xFF, 0xD8]) {
        return None;
    }
    let mut i = 2;
    loop {
        if *b.get(i)? != 0xFF {
            return None;
        }
        let isaret = *b.get(i + 1)?;
        if isaret == 0xFF {
            i += 1;
            continue;
        }
        // Görüntü verisi başladı.
        if matches!(isaret, 0xDA | 0xD9) {
            return None;
        }
        let son = i + 2 + usize::from(u16::from_be_bytes([*b.get(i + 2)?, *b.get(i + 3)?]));
        if isaret == 0xE1 && b.get(i + 4..i + 10)? == b"Exif\0\0" {
            return (son <= b.len() && son > i + 10).then_some((i, son));
        }
        if son < i + 4 {
            return None;
        }
        i = son;
    }
}

struct Tiff<'a> {
    b: &'a [u8],
    buyuk: bool,
}

impl<'a> Tiff<'a> {
    fn yeni(b: &'a [u8]) -> Option<Self> {
        let t = Self { b, buyuk: match b.get(..2)? {
            b"MM" => true,
            b"II" => false,
            _ => return None,
        } };
        (t.u16(2)? == 42).then_some(t)
    }
    fn u16(&self, i: usize) -> Option<u16> {
        let x = self.b.get(i..i.checked_add(2)?)?.try_into().ok()?;
        Some(if self.buyuk { u16::from_be_bytes(x) } else { u16::from_le_bytes(x) })
    }
    fn u32(&self, i: usize) -> Option<usize> {
        let x = self.b.get(i..i.checked_add(4)?)?.try_into().ok()?;
        Some(if self.buyuk { u32::from_be_bytes(x) } else { u32::from_le_bytes(x) } as usize)
    }
    /// Etiketin 12 baytlık kaydının yeri.
    fn etiket(&self, ifd: usize, no: u16) -> Option<usize> {
        let n = usize::from(self.u16(ifd)?);
        (0..n).map(|k| ifd + 2 + k * 12).find(|e| self.u16(*e) == Some(no))
    }
}

fn exif_tarihi(b: &[u8]) -> Option<An> {
    let t = Tiff::yeni(b)?;
    let exif = t.u32(t.etiket(t.u32(4)?, 0x8769)? + 8)?;
    // DateTimeOriginal, yoksa DateTimeDigitized.
    [0x9003, 0x9004].iter().find_map(|no| {
        let yer = t.u32(t.etiket(exif, *no)? + 8)?;
        tarih_coz(t.b.get(yer..yer.checked_add(19)?)?)
    })
}

/// "2024:05:03 14:30:12"
fn tarih_coz(b: &[u8]) -> Option<An> {
    let s = std::str::from_utf8(b).ok()?;
    let v: Vec<u32> = s.split([':', ' ']).map(|p| p.bytes().all(|c| c.is_ascii_digit()).then(|| p.parse().ok()).flatten()).collect::<Option<_>>()?;
    let [y, a, g, sa, dk, sn] = v[..] else { return None };
    let artik = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    let gunler = match a {
        2 => 28 + artik as u32,
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => return None,
    };
    ((1900..=2200).contains(&y) && (1..=gunler).contains(&g) && sa < 24 && dk < 60 && sn < 60).then_some((y, a, g, sa, dk, sn))
}

/// Resmin yan durduğunu söyleyen EXIF yönü (2-8), düzse `false`.
pub fn yan_mi(tiff: &[u8]) -> bool {
    let yon = || {
        let t = Tiff::yeni(tiff)?;
        t.u16(t.etiket(t.u32(4)?, 0x0112)? + 8)
    };
    yon().is_some_and(|y| (2..=8).contains(&y))
}

#[cfg(test)]
pub mod tests {
    use super::super::kaynak::testler::Alan;
    use super::super::kaynak::{listele, Suzgec};
    use super::*;

    /// APP0 + EXIF APP1 (yön 6 ve çekim tarihi) taşıyan en küçük JPEG.
    pub fn exifli(tarih: &str, buyuk: bool) -> Vec<u8> {
        let k = |v: u16| if buyuk { v.to_be_bytes() } else { v.to_le_bytes() };
        let u = |v: u32| if buyuk { v.to_be_bytes() } else { v.to_le_bytes() };
        let mut t: Vec<u8> = if buyuk { b"MM".to_vec() } else { b"II".to_vec() };
        t.extend(k(42));
        t.extend(u(8));
        t.extend(k(2));
        t.extend([&k(0x0112)[..], &k(3), &u(1), &k(6), &k(0)].concat());
        t.extend([&k(0x8769)[..], &k(4), &u(1), &u(38)].concat());
        t.extend(u(0));
        t.extend(k(1));
        t.extend([&k(0x9003)[..], &k(2), &u(20), &u(56)].concat());
        t.extend(u(0));
        assert_eq!(t.len(), 56);
        t.extend(tarih.as_bytes());
        t.push(0);
        let mut b = vec![0xFF, 0xD8, 0xFF, 0xE0, 0, 4, 1, 1, 0xFF, 0xE1];
        b.extend(((t.len() + 8) as u16).to_be_bytes());
        b.extend(b"Exif\0\0");
        b.extend(t);
        b.extend([0xFF, 0xD9]);
        b
    }

    #[test]
    fn exif_okunur_bozugu_cokertmez() {
        let a = Alan::yeni("exif");
        for buyuk in [true, false] {
            let b = exifli("2024:05:03 14:30:12", buyuk);
            assert_eq!(cekim_ani(&a.yaz("a.JPG", &b)), Some((2024, 5, 3, 14, 30, 12)));
            let (x, y) = exif_bolumu(&b).unwrap();
            assert!(yan_mi(&b[x + 10..y]));
            // Kesik ve bozuk dosyalar panik üretmez.
            for n in 0..b.len() {
                let _ = exif_bolumu(&b[..n]).and_then(|(x, y)| exif_tarihi(&b[x + 10..y]));
                for v in [0, 0x7F, 0xFF] {
                    let mut c = b.clone();
                    c[n] = v;
                    let _ = exif_bolumu(&c).map(|(x, y)| (exif_tarihi(&c[x + 10..y]), yan_mi(&c[x + 10..y])));
                }
            }
        }
        for t in ["0000:00:00 00:00:00", "2023:02:29 10:00:00", "2024:13:01 10:00:00", "    :  :     :  :  ", "2024:05:03 24:00:00"] {
            assert_eq!(cekim_ani(&a.yaz("b.jpg", exifli(t, true))), None, "{t}");
        }
        let mut h = b"....ftypheic....".to_vec();
        h.extend(&exifli("2022:01:02 03:04:05", false)[12..]);
        assert_eq!(cekim_ani(&a.yaz("c.heic", h)), Some((2022, 1, 2, 3, 4, 5)));
    }

    fn plan(a: &Alan, kural: Kural) -> Plan {
        planla(&a.0, listele(&a.0, &Suzgec::default()).unwrap().dosyalar, &kural, &|| false).unwrap()
    }
    fn cift(p: &Plan) -> Vec<(&str, &str)> {
        p.adlar.iter().map(|(d, y)| (d.ad(), y.as_str())).collect()
    }

    #[test]
    fn tarihe_gore() {
        let a = Alan::yeni("tarih");
        a.yaz("z.jpg", exifli("2024:05:03 14:30:12", true));
        a.yaz("b.jpg", exifli("2024:05:03 14:30:12", true));
        a.yaz("not.txt", "x");
        let p = plan(&a, Kural::Tarih);
        assert_eq!(cift(&p)[..2], [("b.jpg", "2024-05-03 14.30.12.jpg"), ("z.jpg", "2024-05-03 14.30.12 (2).jpg")]);
        assert_eq!((p.adlar.len(), p.tarihsiz), (3, 1));
        // İkinci kez çalıştırınca adlar oynamaz.
        for (d, y) in &p.adlar {
            std::fs::rename(&d.yol, a.0.join(y)).unwrap();
        }
        assert_eq!(cift(&plan(&a, Kural::Tarih)), []);
    }

    #[test]
    fn sira_ve_degistir() {
        let a = Alan::yeni("sira");
        for x in ["IMG_2.jpg", "IMG_10.jpg", "IMG_1.PNG", "Tatil 10.jpg", "nul_.txt"] {
            a.yaz(x, "x");
        }
        let p = plan(&a, Kural::Sira("Yaz".into()));
        assert_eq!(cift(&p), [
            ("IMG_1.PNG", "Yaz 01.PNG"), ("IMG_2.jpg", "Yaz 02.jpg"), ("IMG_10.jpg", "Yaz 03.jpg"), ("nul_.txt", "Yaz 04.txt"), ("Tatil 10.jpg", "Yaz 05.jpg"),
        ]);
        let p = plan(&a, Kural::Degistir("IMG_".into(), "Tatil ".into()));
        assert_eq!(cift(&p), [("IMG_1.PNG", "Tatil 1.PNG"), ("IMG_2.jpg", "Tatil 2.jpg")]);
        assert!(p.atlanan.len() == 1 && p.atlanan[0].contains("IMG_10.jpg"), "{:?}", p.atlanan);
        let p = plan(&a, Kural::Degistir("_".into(), "".into()));
        assert!(p.atlanan.iter().any(|x| x.contains("NUL")) && p.adlar.len() == 3, "{p:?}");
        assert!(planla(&a.0, vec![], &Kural::Sira("a:b".into()), &|| false).is_err());
        assert!(planla(&a.0, vec![], &Kural::Degistir("".into(), "b".into()), &|| false).is_err());
    }

    #[test]
    fn harf_ve_gecersiz_ad() {
        assert_eq!(harf("IMG_Şiir", false), "ımg_şiir");
        assert_eq!(harf("IMG_1", false), "img_1");
        assert_eq!(harf("çizim ışık", true), "ÇİZİM IŞIK");
        assert_eq!(harf("film", true), "FILM");
        for (k, u) in [("CON", ""), ("con", ".txt"), ("com1", ".jpg"), ("LPT³", ""), ("nul.x", ".y"), ("a.", ""), ("a ", ""), ("", ".x"), (" ", ".x"), ("a?b", ""), (".a", ""), ("~a", "")] {
            assert!(ad_gecerli(k, u).is_err(), "{k}{u}");
        }
        for k in ["CONSOLE", "com", "com10", "a.b", "Tatil 01"] {
            assert!(ad_gecerli(k, ".x").is_ok(), "{k}");
        }
    }
}
