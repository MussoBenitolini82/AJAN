//! `/toplu`: dosyalarda toplu iş (PDF birleştirme, adlandırma, taşıma, kopyalama, resim).
//!
//! Her iş önce planını gösterip sorar, var olan dosyayı ezmez, hiçbir şey silmez ve
//! `/toplu geri` ile geri alınır (`%LOCALAPPDATA%\Ajan\toplu_gunluk.json`).
mod adlandir;
mod ayikla;
mod gezgin;
mod gunluk;
mod kaynak;
mod pdf;
mod resim;

use crate::araclar::{benzersiz_hedef_yol, gorsel_bul, kucuk_yol, tirnak_temizle, GorselIslem};
use adlandir::Kural;
use guvenlik::fold;
use gunluk::{Adim, Is, Ortam, Rapor, Tur};
use kaynak::{ad, bul, boyut_yaz, klasor_yolu, sistem_degil, Dosya, Kaynak, Suzgec};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const KULLANIM: &str = "Kullanım:\n\
  `/toplu pdf <klasör | \"a.pdf\" \"b.pdf\" | secili> [-> ad.pdf]` — PDF'leri birleştirir\n\
  `/toplu pdf ayir 3-7 <dosya.pdf> [-> ad.pdf]` — o sayfaları yeni dosyaya alır\n\
  `/toplu pdf bol 10 <dosya.pdf>` — 10'ar sayfalık dosyalara böler\n\
  `/toplu ad tarih [tur:fotograf] <klasör>` — çekim tarihine göre adlandırır\n\
  `/toplu ad sira \"Tatil\" <klasör>` — Tatil 01, Tatil 02, …\n\
  `/toplu ad degistir \"IMG_\" \"Tatil \" <klasör>` — addaki metni değiştirir\n\
  `/toplu ad buyuk <klasör>`, `/toplu ad kucuk <klasör>` — büyük ya da küçük harf\n\
  `/toplu tasi pdf indirilenler -> belgeler\\Ders` — türüne göre taşır (`hepsi`, `resim`, `zip`, …)\n\
  `/toplu kopyala hepsi ad:fatura <klasör> -> <klasör>` — adında geçene göre kopyalar\n\
  `/toplu resim kucult 1280 <klasör>`, `/toplu resim jpg <klasör>`, `/toplu resim png <klasör>`\n\
  `/toplu geri` — son toplu işi geri alır\n\
Klasör yerine `secili` yazarsan Explorer'da seçtiğin dosyalar alınır.";

const VAZGECILDI: &str = "Tamam, hiçbir dosyaya dokunmadım.";

/// Son geri alınabilir toplu işin başlangıcı.
pub fn son_zaman() -> Option<SystemTime> {
    let l = gunluk::oku(&gunluk::yol().ok()?).ok()?;
    Some(UNIX_EPOCH + Duration::from_millis(l.last()?.no))
}

/// `/toplu ...` komutunu yürütür. Uzun sürebilir; `iptal` dosyalar arasında yoklanır.
pub fn komut_isle(arg: &str, onayla: &dyn Fn(&str) -> bool, iptal: &dyn Fn() -> bool, durum: &dyn Fn(&str)) -> String {
    let is = || {
        let o = Ortam { gunluk: gunluk::yol()?, onayla, iptal, durum };
        isle(arg, &o)
    };
    is().unwrap_or_else(|e| format!("Toplu iş yapılamadı: {e}"))
}

fn isle(arg: &str, o: &Ortam) -> Result<String, String> {
    let arg = arg.trim();
    let arg = arg.strip_prefix("/toplu").unwrap_or(arg).trim();
    let (sol, hedef) = ok_ayir(arg);
    let (komut, kalan) = soz_al(sol);
    match fold(&komut).as_str() {
        "pdf" => pdf_isle(kalan, hedef, o),
        "ad" | "adlandir" => ad_isle(kalan, hedef, o),
        "tasi" => tasi_isle(kalan, hedef, false, o),
        "kopyala" => tasi_isle(kalan, hedef, true, o),
        "resim" | "gorsel" => resim_isle(kalan, hedef, o),
        "geri" | "geri-al" | "gerial" => gunluk::geri_al(o),
        _ => Ok(KULLANIM.into()),
    }
}

/// Tırnak dışındaki son `->` işaretinden böler.
fn ok_ayir(s: &str) -> (&str, Option<&str>) {
    let mut tirnak = false;
    let mut yer = None;
    for (i, c) in s.char_indices() {
        match c {
            '"' => tirnak = !tirnak,
            '→' if !tirnak => yer = Some((i, 3)),
            '-' if !tirnak && s[i..].starts_with("->") => yer = Some((i, 2)),
            _ => {}
        }
    }
    yer.map_or((s, None), |(i, n)| (s[..i].trim(), Some(s[i + n..].trim())))
}

/// İlk sözü (tırnaklıysa tırnaksız halini) ve kalanı verir.
fn soz_al(s: &str) -> (String, &str) {
    let s = s.trim_start();
    let mut tirnak = false;
    let mut soz = String::new();
    for (i, c) in s.char_indices() {
        match c {
            '"' => tirnak = !tirnak,
            c if c.is_whitespace() && !tirnak => return (soz, s[i..].trim()),
            c => soz.push(c),
        }
    }
    (soz, "")
}

/// Baştaki `tur:...` ve `ad:...` seçimlerini süzgece ekler.
fn secenekler<'a>(mut s: &'a str, suzgec: &mut Suzgec) -> Result<&'a str, String> {
    loop {
        let (soz, kalan) = soz_al(s);
        match soz.split_once(':').map(|(k, d)| (fold(k), d)) {
            Some((k, d)) if k == "tur" => suzgec.tur(d)?,
            Some((k, d)) if k == "ad" => suzgec.parca(d),
            _ => return Ok(s),
        }
        s = kalan;
    }
}

/// Planın başına: önceki iş yarıda kaldıysa kullanıcı bilsin.
fn sor(o: &Ortam, plan: String) -> bool {
    let yarim = if gunluk::yarim_var_mi(&o.gunluk) {
        "Dikkat: önceki bir toplu iş yarıda kalmış. Önce `/toplu geri` ile onu geri almak istersen vazgeç.\n\n"
    } else {
        ""
    };
    (o.onayla)(&format!("{yarim}{plan}"))
}

fn liste(satirlar: impl ExactSizeIterator<Item = String>) -> String {
    const GOSTER: usize = 20;
    let n = satirlar.len();
    let mut s = satirlar.take(GOSTER).collect::<Vec<_>>().join("\n");
    if n > GOSTER {
        s.push_str(&format!("\n… ve {} dosya daha", n - GOSTER));
    }
    s
}

fn uyari_ekle(plan: &mut String, baslik: &str, uyarilar: &[String]) {
    if !uyarilar.is_empty() {
        plan.push_str(&format!("\n\n{baslik} ({}):\n{}", uyarilar.len(), liste(uyarilar.iter().map(|u| format!("- {u}")))));
    }
}

fn sonuc(r: &Rapor, ne: &str) -> String {
    let geri = if r.tamam > 0 { "\nGeri almak için \"toplu işi geri al\" yaz." } else { "" };
    format!("{} dosya {ne}.{}{geri}", r.tamam, r.ek())
}

fn simdi() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64)
}

// --- yeniden adlandırma ---------------------------------------------------------------------

fn ad_isle(kalan: &str, hedef: Option<&str>, o: &Ortam) -> Result<String, String> {
    let (tur, kalan) = soz_al(kalan);
    let mut suzgec = Suzgec::default();
    let kalan = secenekler(kalan, &mut suzgec)?;
    let (kural, kalan) = match fold(&tur).as_str() {
        "tarih" => (Kural::Tarih, kalan),
        "buyuk" => (Kural::Buyuk, kalan),
        "kucuk" => (Kural::Kucuk, kalan),
        "sira" => {
            let (onek, k) = soz_al(kalan);
            (Kural::Sira(onek), k)
        }
        "degistir" => {
            let (eski, k) = soz_al(kalan);
            let (yeni, k) = soz_al(k);
            (Kural::Degistir(eski, yeni), k)
        }
        _ => return Ok(KULLANIM.into()),
    };
    if hedef.is_some() {
        return Err("Adlandırmada `->` kullanılmaz.".into());
    }
    let kalan = secenekler(kalan, &mut suzgec)?;
    let k = bul(kalan, &suzgec)?;
    if k.dosyalar.is_empty() {
        return Ok(format!("`{}` içinde uyan dosya yok.", k.klasor.display()));
    }
    (o.durum)(&format!("{} dosyaya bakılıyor", k.dosyalar.len()));
    let p = adlandir::planla(&k.klasor, k.dosyalar, &kural, o.iptal)?;
    if p.adlar.is_empty() {
        let mut m = "Değişecek ad yok.".to_string();
        uyari_ekle(&mut m, "Atlananlar", &p.atlanan);
        return Ok(m);
    }
    let mut plan = format!("{} dosyanın adı değişecek ({}):\n\n{}", p.adlar.len(), k.klasor.display(), liste(p.adlar.iter().map(|(d, y)| format!("{} -> {y}", d.ad()))));
    if p.tarihsiz > 0 {
        plan.push_str(&format!("\n\n{} dosyada çekim tarihi yok; onlarda son değişiklik tarihi kullanılacak.", p.tarihsiz));
    }
    uyari_ekle(&mut plan, "Atlanacaklar", &p.atlanan);
    if !sor(o, plan) {
        return Ok(VAZGECILDI.into());
    }
    let adimlar = p.adlar.iter().map(|(d, y)| adim(d, d.yol.with_file_name(y))).collect();
    let r = gunluk::tasi(Is::yeni("yeniden adlandırma", Tur::Tasi, adimlar), o)?;
    Ok(sonuc(&r, "yeniden adlandırıldı"))
}

fn adim(d: &Dosya, yeni: PathBuf) -> Adim {
    Adim { eski: d.yol.clone(), yeni, ara: false, capraz: false, boyut: d.boyut, degisim: d.degisim }
}

// --- taşıma ve kopyalama --------------------------------------------------------------------

fn tasi_isle(kalan: &str, hedef: Option<&str>, kopya: bool, o: &Ortam) -> Result<String, String> {
    let Some(hedef) = hedef.filter(|h| !h.is_empty()) else {
        return Err("Nereye? Örnek: `/toplu tasi pdf indirilenler -> belgeler\\Ders`".into());
    };
    let mut suzgec = Suzgec::default();
    let mut kalan = secenekler(kalan, &mut suzgec)?;
    // `/toplu tasi secili -> ...` süzgeçsiz de olur.
    if !kaynak::secili_mi(kalan) && suzgec == Suzgec::default() {
        let (tur, k) = soz_al(kalan);
        suzgec.tur(&tur)?;
        kalan = secenekler(k, &mut suzgec)?;
    }
    let k = bul(kalan, &suzgec)?;
    let hedef = klasor_yolu(hedef)?;
    sistem_degil(&hedef)?;
    let mut klasorler = vec![];
    if !hedef.is_dir() {
        // Yalnız son klasör açılır; yanlış yazılmış uzun yol baştan kurulmasın.
        if hedef.exists() || !hedef.parent().is_some_and(Path::is_dir) {
            return Err(format!("Hedef klasör yok: `{}`", hedef.display()));
        }
        adlandir::ad_gecerli(ad(&hedef), "")?;
        klasorler.push(hedef.clone());
    }
    let ayni = std::fs::canonicalize(&hedef).is_ok_and(|h| std::fs::canonicalize(&k.klasor).is_ok_and(|k| k == h));
    if ayni {
        return Err("Kaynak ve hedef aynı klasör.".into());
    }

    let mut ayrilan = HashSet::new();
    let (mut dosyalar, mut adimlar, mut atlanan) = (vec![], vec![], vec![]);
    let capraz = !kopya && !gezgin::ayni_surucu(&k.klasor, &hedef);
    for d in k.dosyalar {
        let ilk = hedef.join(d.ad());
        if kopya && Dosya::oku(&ilk).is_ok_and(|v| v.boyut == d.boyut && v.degisim.abs_diff(d.degisim) <= 2_000_000_000) {
            atlanan.push(format!("`{}` orada zaten var.", d.ad()));
            continue;
        }
        let y = benzersiz_hedef_yol(&hedef, d.ad(), &ayrilan);
        ayrilan.insert(kucuk_yol(&y));
        adimlar.push(Adim { capraz, ..adim(&d, y) });
        dosyalar.push(d);
    }
    if adimlar.is_empty() {
        let mut m = format!("`{}` içinde {} dosya yok.", k.klasor.display(), if kopya { "kopyalanacak" } else { "taşınacak" });
        uyari_ekle(&mut m, "Atlananlar", &atlanan);
        return Ok(m);
    }
    let boyut: u64 = dosyalar.iter().map(|d| d.boyut).sum();
    let mut plan = format!(
        "{} dosya ({}) {}:\n{} -> {}{}\n\n{}",
        adimlar.len(),
        boyut_yaz(boyut),
        if kopya { "kopyalanacak" } else { "taşınacak" },
        k.klasor.display(),
        hedef.display(),
        if klasorler.is_empty() { "" } else { " (bu klasör açılacak)" },
        liste(adimlar.iter().map(|a| if ad(&a.eski) == ad(&a.yeni) { ad(&a.eski).to_string() } else { format!("{} -> {} (aynı ad var)", ad(&a.eski), ad(&a.yeni)) }))
    );
    if capraz {
        plan.push_str("\n\nBaşka sürücüye: her dosya kopyalanıp doğrulandıktan sonra eski yerinden kaldırılacak.");
    }
    uyari_ekle(&mut plan, "Atlanacaklar", &atlanan);
    if !sor(o, plan) {
        return Ok(VAZGECILDI.into());
    }
    let mut is = Is::yeni(if kopya { "kopyalama" } else { "taşıma" }, if kopya { Tur::Uret } else { Tur::Tasi }, adimlar);
    is.klasorler = klasorler;
    if kopya {
        return Ok(sonuc(&gunluk::uret(is, o, &mut gunluk::kopya_uret(&dosyalar, o.iptal))?, "kopyalandı"));
    }
    Ok(sonuc(&gunluk::tasi(is, o)?, "taşındı"))
}

// --- resim ----------------------------------------------------------------------------------

fn resim_isle(kalan: &str, hedef: Option<&str>, o: &Ortam) -> Result<String, String> {
    let (ne, mut kalan) = soz_al(kalan);
    let islem = match fold(&ne).as_str() {
        "jpg" | "jpeg" => GorselIslem::Jpg,
        "png" => GorselIslem::Png,
        "kucult" => {
            let (g, k) = soz_al(kalan);
            match g.parse::<u32>() {
                Ok(g) if (16..=16_384).contains(&g) => {
                    kalan = k;
                    GorselIslem::Kucult(g)
                }
                Ok(_) => return Err("Genişlik 16 ile 16384 arasında olmalı.".into()),
                Err(_) => GorselIslem::Kucult(1280),
            }
        }
        _ => return Ok(KULLANIM.into()),
    };
    if hedef.is_some() {
        return Err("Resimde `->` kullanılmaz; yeni dosyalar aynı klasörde bir alt klasöre yazılır.".into());
    }
    let mut suzgec = Suzgec::default();
    let kalan = secenekler(kalan, &mut suzgec)?;
    let k = bul(kalan, &suzgec)?;
    let alt = k.klasor.join(match islem {
        GorselIslem::Jpg => "JPG".to_string(),
        GorselIslem::Png => "PNG".to_string(),
        GorselIslem::Kucult(g) => format!("Küçük {g}"),
    });
    if alt.exists() && !alt.is_dir() {
        return Err(format!("`{}` adında bir dosya var; klasör açılamıyor.", ad(&alt)));
    }
    let mut ayrilan = HashSet::new();
    let (mut dosyalar, mut adimlar, mut atlanan) = (vec![], vec![], vec![]);
    let an = simdi();
    for d in k.dosyalar {
        let uz = d.yol.extension().and_then(|u| u.to_str()).unwrap_or("").to_ascii_lowercase();
        if !resim::TURLER.contains(&uz.as_str()) {
            if crate::araclar::kategori_bul(&uz) == "Görseller" {
                atlanan.push(format!("`{}`: bu tür desteklenmiyor.", d.ad()));
            }
            continue;
        }
        let Some(yeni_uz) = resim::cikti_uzantisi(&uz, islem) else { continue };
        let y = alt.join(d.ad()).with_extension(yeni_uz);
        if y.exists() {
            atlanan.push(format!("`{}` daha önce yapılmış.", d.ad()));
            continue;
        }
        let y = benzersiz_hedef_yol(&alt, ad(&y), &ayrilan);
        ayrilan.insert(kucuk_yol(&y));
        // Üretilenin tarihi şimdi; geri alırken bizim dosyamız olduğu bundan anlaşılır.
        adimlar.push(Adim { boyut: 0, degisim: an, ..adim(&d, y) });
        dosyalar.push((d, yeni_uz));
    }
    if adimlar.is_empty() {
        let mut m = format!("`{}` içinde yapılacak resim yok.", k.klasor.display());
        uyari_ekle(&mut m, "Atlananlar", &atlanan);
        return Ok(m);
    }
    let ne = match islem {
        GorselIslem::Jpg => "JPG'ye çevrilecek".to_string(),
        GorselIslem::Png => "PNG'ye çevrilecek".to_string(),
        GorselIslem::Kucult(g) => format!("{g} piksel genişliğe küçültülecek (zaten küçük olanlar atlanır)"),
    };
    let mut plan = format!(
        "{} resim {ne}.\nYeni dosyalar: {}\nÖzgün resimler değişmez.\n\n{}",
        adimlar.len(),
        alt.display(),
        liste(dosyalar.iter().map(|(d, _)| d.ad().to_string()))
    );
    uyari_ekle(&mut plan, "Atlanacaklar", &atlanan);
    if !sor(o, plan) {
        return Ok(VAZGECILDI.into());
    }
    let mut is = Is::yeni("resim işleme", Tur::Uret, adimlar);
    if !alt.exists() {
        is.klasorler.push(alt.clone());
    }
    let (mut kucuk, mut yan) = (0, 0);
    let r = gunluk::uret(is, o, &mut |i, g| {
        let (d, uz) = &dosyalar[i];
        if !d.ayni_mi() {
            return Err("plandan sonra değişti, atlandı.".into());
        }
        let (yazildi, y) = resim::isle(&d.yol, g, uz, islem)?;
        kucuk += !yazildi as usize;
        yan += y as usize;
        Ok(yazildi)
    })?;
    let mut m = sonuc(&r, &format!("`{}` klasörüne yazıldı", alt.display()));
    if kucuk > 0 {
        m.push_str(&format!("\n{kucuk} resim zaten küçüktü."));
    }
    if yan > 0 {
        m.push_str(&format!("\n{yan} fotoğraf yan görünebilir: çekim yönü bilgisi PNG'ye taşınmıyor."));
    }
    Ok(m)
}

// --- PDF ------------------------------------------------------------------------------------

fn pdf_isle(kalan: &str, hedef: Option<&str>, o: &Ortam) -> Result<String, String> {
    let (ilk, k) = soz_al(kalan);
    match fold(&ilk).as_str() {
        "ayir" => {
            let (aralik, k) = soz_al(k);
            pdf_ayir(&aralik, k, hedef, o)
        }
        "bol" => {
            if hedef.is_some() {
                return Err("`pdf bol` kendi parçalarını oluşturur; `-> hedef` kullanma.".into());
            }
            let (n, k) = soz_al(k);
            pdf_bol(&n, k, o)
        }
        "birlestir" => pdf_birlestir(k, hedef, o),
        _ => pdf_birlestir(kalan, hedef, o),
    }
}

/// Adı verilen dosya: tam yol ya da bilinen klasörlerde aranacak ad.
fn dosya_bul(s: &str) -> Result<Dosya, String> {
    let y = gorsel_bul(s).map_err(|e| e.replace("adlı görseli", "adlı dosyayı"))?;
    // `C:/a/x.pdf` -> `C:\a\x.pdf`
    let y: PathBuf = y.components().collect();
    Dosya::oku(&y).map_err(|_| format!("Dosya bulunamadı: `{}`", y.display()))
}

fn pdf_kaynak(s: &str) -> Result<Kaynak, String> {
    let mut suzgec = Suzgec::default();
    suzgec.tur("pdf")?;
    let s = secenekler(s, &mut suzgec)?;
    if s.is_empty() {
        return Err("Hangi PDF'ler? Klasör, dosya adları ya da `secili` yaz.".into());
    }
    let mut sozler = vec![];
    let mut k = s;
    while !k.is_empty() {
        let (soz, kalan) = soz_al(k);
        sozler.push(soz);
        k = kalan;
    }
    if sozler.is_empty() {
        return Err("Hangi PDF'ler? Klasör, dosya adları ya da `secili` yaz.".into());
    }
    let pdf_mi = |s: &String| s.to_ascii_lowercase().ends_with(".pdf");
    // Tırnaksız tek yol boşluk içerebilir: her söz .pdf ile bitmiyorsa bütünü tek addır.
    let dosyalar: Vec<Dosya> = if sozler.iter().all(pdf_mi) {
        sozler.iter().map(|s| dosya_bul(s)).collect::<Result<_, _>>()?
    } else if pdf_mi(&tirnak_temizle(s).to_string()) {
        vec![dosya_bul(s)?]
    } else {
        return bul(s, &suzgec);
    };
    let klasor = dosyalar[0].yol.parent().map(Path::to_path_buf).unwrap_or_default();
    Ok(Kaynak { klasor, dosyalar })
}

/// `-> ad.pdf` ya da varsayılan ad; var olan dosyanın yerine geçmez.
fn pdf_hedefi(hedef: Option<&str>, klasor: &Path, varsayilan: &str) -> Result<PathBuf, String> {
    let h = hedef.map(tirnak_temizle).filter(|h| !h.is_empty()).unwrap_or(varsayilan);
    let h = if h.to_ascii_lowercase().ends_with(".pdf") { h.to_string() } else { format!("{h}.pdf") };
    let (klasor, isim) = match h.rfind(['\\', '/']) {
        Some(i) => (klasor_yolu(&h[..=i])?, h[i + 1..].to_string()),
        None => (klasor.to_path_buf(), h),
    };
    if !klasor.is_dir() {
        return Err(format!("Hedef klasör yok: `{}`", klasor.display()));
    }
    adlandir::ad_gecerli(&isim[..isim.len() - 4], ".pdf")?;
    sistem_degil(&klasor)?;
    Ok(benzersiz_hedef_yol(&klasor, &isim, &HashSet::new()))
}

fn pdf_ac(d: &Dosya) -> Result<pdf::Belge, String> {
    pdf::Belge::ac(&d.yol).map_err(|e| format!("`{}`: {e}.", d.ad()))
}

const EKSILEN: &str = "\n\nYer imleri ve doldurulabilir form özelliği yeni dosyaya geçmez; sayfaların görünümü aynı kalır.";

/// Alınmayan sayfaların içeriğini dışarıda bırakır; emin olunamazsa planda söyler.
fn pdf_ayikla(b: &mut pdf::Belge, secim: &[usize], plan: &mut String, o: &Ortam) {
    (o.durum)("Sayfaların kullandığı resim ve yazılar ayrılıyor");
    if !b.ayikla(secim) {
        plan.push_str("\n\nDikkat: bu PDF'in içeriğini tam ayıklayamadım. Almadığın sayfaların resim ya da yazıları yeni dosyanın içinde gizli kalabilir; gizli bilgi varsa bu dosyayı paylaşma.");
    }
}

fn pdf_adimi(yeni: PathBuf, eski: PathBuf, an: u64) -> Adim {
    Adim { eski, yeni, ara: false, capraz: false, boyut: 0, degisim: an }
}

fn pdf_birlestir(s: &str, hedef: Option<&str>, o: &Ortam) -> Result<String, String> {
    let mut k = pdf_kaynak(s)?;
    // Klasörde önceki birleştirmenin sonucu varsa sayfalar iki kez girmesin.
    let kucuk = |y: &Path| y.to_string_lossy().to_lowercase();
    let onceki: HashSet<String> =
        gunluk::oku(&o.gunluk)?.into_iter().filter(|i| i.ad == PDF_BIRLESTIRME).flat_map(|i| i.adimlar).map(|a| kucuk(&a.yeni)).collect();
    let mut notlar = vec![];
    if !s.to_ascii_lowercase().contains(".pdf") && !kaynak::secili_mi(s) {
        k.dosyalar.retain(|d| {
            let eski = onceki.contains(&kucuk(&d.yol));
            if eski {
                notlar.push(format!("`{}` önceki birleştirmenin sonucu.", d.ad()));
            }
            !eski
        });
    }
    if k.dosyalar.len() < 2 {
        return Err(format!("Birleştirmek için en az iki PDF gerekli; {} tane buldum.", k.dosyalar.len()));
    }
    let toplam: u64 = k.dosyalar.iter().map(|d| d.boyut).sum();
    if toplam > pdf::EN_BUYUK {
        return Err(format!("PDF'ler toplam {}; en çok {} birleştirebilirim.", boyut_yaz(toplam), boyut_yaz(pdf::EN_BUYUK)));
    }
    let hedef = pdf_hedefi(hedef, &k.klasor, "Birleşik.pdf")?;
    let mut belgeler = vec![];
    for (i, d) in k.dosyalar.iter().enumerate() {
        if (o.iptal)() {
            return Ok(VAZGECILDI.into());
        }
        (o.durum)(&format!("{}/{} okunuyor: {}", i + 1, k.dosyalar.len(), d.ad()));
        belgeler.push(pdf_ac(d)?);
    }
    let sayfa: usize = belgeler.iter().map(|b| b.sayfa_sayisi()).sum();
    let mut plan = format!(
        "{} PDF bu sırayla birleştirilecek ({sayfa} sayfa, {}):\n\n{}\n\nYeni dosya: {}\nÖzgün dosyalar değişmez.",
        belgeler.len(),
        boyut_yaz(toplam),
        liste(k.dosyalar.iter().zip(&belgeler).enumerate().map(|(i, (d, b))| format!("{}. {} ({} sayfa)", i + 1, d.ad(), b.sayfa_sayisi()))),
        hedef.display()
    );
    if belgeler.iter().any(|b| b.eksilen) {
        plan.push_str(EKSILEN);
    }
    uyari_ekle(&mut plan, "Atlanacaklar", &notlar);
    if !sor(o, plan) {
        return Ok(VAZGECILDI.into());
    }
    if let Some(d) = k.dosyalar.iter().find(|d| !d.ayni_mi()) {
        return Err(format!("`{}` plandan sonra değişti; yeniden dene.", d.ad()));
    }
    let is = Is::yeni(PDF_BIRLESTIRME, Tur::Uret, vec![pdf_adimi(hedef.clone(), PathBuf::new(), simdi())]);
    let mut belgeler = belgeler.into_iter();
    let r = gunluk::uret(is, o, &mut |_, g| {
        let mut y = pdf::Yapici::yeni();
        for b in belgeler.by_ref() {
            if (o.iptal)() {
                return Err("durduruldu".into());
            }
            y.ekle(&b, &(0..b.sayfa_sayisi()).collect::<Vec<_>>())?;
        }
        (o.durum)("Yazılıyor ve doğrulanıyor");
        y.yaz(g).map(|_| true)
    })?;
    pdf_sonuc(&r, &hedef, sayfa)
}

const PDF_BIRLESTIRME: &str = "PDF birleştirme";

fn pdf_sonuc(r: &Rapor, hedef: &Path, sayfa: usize) -> Result<String, String> {
    if r.tamam == 0 {
        return if r.durduruldu { Ok("Durdurdum; yeni dosya oluşmadı.".into()) } else { Err(format!("yeni dosya oluşmadı.{}", r.ek())) };
    }
    Ok(format!("Hazır: `{}` ({sayfa} sayfa).{}\nGeri almak için \"toplu işi geri al\" yaz.", hedef.display(), r.ek()))
}

fn tek_pdf(s: &str) -> Result<(Kaynak, pdf::Belge), String> {
    let k = pdf_kaynak(s)?;
    let [d] = &k.dosyalar[..] else { return Err("Bunun için tek bir PDF seç ya da yolunu yaz.".into()) };
    if d.boyut > pdf::EN_BUYUK {
        return Err(format!("`{}` çok büyük ({}).", d.ad(), boyut_yaz(d.boyut)));
    }
    let b = pdf_ac(d)?;
    Ok((k, b))
}

fn pdf_ayir(aralik: &str, s: &str, hedef: Option<&str>, o: &Ortam) -> Result<String, String> {
    let (k, mut b) = tek_pdf(s)?;
    let d = &k.dosyalar[0];
    let secim = pdf::aralik(aralik, b.sayfa_sayisi())?;
    let kok = d.yol.file_stem().and_then(|s| s.to_str()).unwrap_or("Sayfalar");
    let hedef = pdf_hedefi(hedef, &k.klasor, &format!("{kok} (sayfa {}).pdf", aralik.trim_end_matches('-').replace(' ', "")))?;
    let mut plan = format!(
        "{} ({} sayfa) dosyasının {} sayfası yeni dosyaya alınacak: {aralik}\n\nYeni dosya: {}\nÖzgün dosya değişmez.",
        d.ad(), b.sayfa_sayisi(), secim.len(), hedef.display()
    );
    if secim.iter().collect::<HashSet<_>>().len() < b.sayfa_sayisi() {
        pdf_ayikla(&mut b, &secim, &mut plan, o);
    }
    if b.eksilen {
        plan.push_str(EKSILEN);
    }
    if !sor(o, plan) {
        return Ok(VAZGECILDI.into());
    }
    let is = Is::yeni("PDF sayfa ayırma", Tur::Uret, vec![pdf_adimi(hedef.clone(), d.yol.clone(), simdi())]);
    let r = gunluk::uret(is, o, &mut |_, g| {
        let mut y = pdf::Yapici::yeni();
        y.ekle(&b, &secim)?;
        y.yaz(g).map(|_| true)
    })?;
    pdf_sonuc(&r, &hedef, secim.len())
}

fn pdf_bol(n: &str, s: &str, o: &Ortam) -> Result<String, String> {
    let n: usize = n.parse().ok().filter(|n| *n > 0).ok_or("Kaçar sayfa? Örnek: `/toplu pdf bol 10 rapor.pdf`")?;
    let (k, mut b) = tek_pdf(s)?;
    let d = &k.dosyalar[0];
    let toplam = b.sayfa_sayisi();
    if n >= toplam {
        return Err(format!("PDF zaten {toplam} sayfa; bölünecek bir şey yok."));
    }
    if toplam.div_ceil(n) > 500 {
        return Err("500'den çok dosya çıkardı; sayfa sayısını artır.".into());
    }
    sistem_degil(&k.klasor)?;
    let kok = d.yol.file_stem().and_then(|s| s.to_str()).unwrap_or("PDF");
    let alt = benzersiz_hedef_yol(&k.klasor, &format!("{kok} bölünmüş"), &HashSet::new());
    let hane = toplam.to_string().len();
    let an = simdi();
    let adimlar: Vec<Adim> = (0..toplam).step_by(n).map(|i| {
        let son = (i + n).min(toplam);
        pdf_adimi(alt.join(format!("{kok} {:0hane$}-{son:0hane$}.pdf", i + 1)), d.yol.clone(), an)
    }).collect();
    let mut plan = format!(
        "{} ({toplam} sayfa) {n} sayfalık {} dosyaya bölünecek.\nYeni klasör: {}\nÖzgün dosya değişmez.\n\n{}",
        d.ad(), adimlar.len(), alt.display(), liste(adimlar.iter().map(|a| ad(&a.yeni).to_string()))
    );
    pdf_ayikla(&mut b, &(0..toplam).collect::<Vec<_>>(), &mut plan, o);
    if b.eksilen {
        plan.push_str(EKSILEN);
    }
    if !sor(o, plan) {
        return Ok(VAZGECILDI.into());
    }
    let mut is = Is::yeni("PDF bölme", Tur::Uret, adimlar);
    is.klasorler.push(alt.clone());
    let r = gunluk::uret(is, o, &mut |i, g| {
        let mut y = pdf::Yapici::yeni();
        y.ekle(&b, &(i * n..((i + 1) * n).min(toplam)).collect::<Vec<_>>())?;
        y.yaz(g).map(|_| true)
    })?;
    Ok(sonuc(&r, &format!("`{}` klasörüne yazıldı", alt.display())))
}

// --- cümle ----------------------------------------------------------------------------------

/// Net cümleyi `/toplu ...` komutuna çevirir; emin değilse `None`.
pub fn cumle(metin: &str) -> Option<String> {
    let metin = metin.trim().trim_end_matches(['.', '!', '?', '…']);
    // Adında ok olan yol komutta hedef ayracı sanılırdı.
    if metin.starts_with('/') || metin.contains('\n') || metin.contains("->") || metin.contains('→') || metin.chars().count() > 300 {
        return None;
    }
    let ham: Vec<&str> = metin.split_whitespace().collect();
    let mut v: Vec<(&str, String)> = ham.iter().map(|h| (*h, fold(h).replace('’', "'"))).collect();
    let bos = |s: &str| matches!(s.trim_end_matches(','), "lutfen" | "ajan" | "hadi" | "haydi" | "simdi" | "hey" | "bana");
    while v.first().is_some_and(|s| bos(&s.1)) {
        v.remove(0);
    }
    while v.last().is_some_and(|s| bos(&s.1) || matches!(s.1.as_str(), "misin" | "musun")) {
        v.pop();
    }
    if let Some(s) = v.last_mut() {
        for (uzun, kisa) in [
            ("birlestirir", "birlestir"), ("adlandirir", "adlandir"), ("tasir", "tasi"), ("kopyalar", "kopyala"), ("kucultur", "kucult"),
            ("cevirir", "cevir"), ("donusturur", "donustur"), ("yapar", "yap"), ("alir", "al"), ("isimlendir", "adlandir"),
        ] {
            if s.1 == uzun {
                s.1 = kisa.into();
            }
        }
    }
    let s: Vec<&str> = v.iter().map(|x| x.1.as_str()).collect();
    if matches!(
        s[..],
        ["toplu", "isi" | "islemi", "geri", "al"] | ["son", "toplu", "isi" | "islemi", "geri", "al"]
    ) {
        return Some("/toplu geri".into());
    }
    let (kaynak, i) = cumle_kaynagi(&v)?;
    let (tur, j) = cumle_nesnesi(&s[i..])?;
    let is = &s[i + j..];
    // "bu PDF'ler" yalnız seçimdir; fiil de net olmalı.
    let resim = matches!(tur, "resim" | "fotograf" | "png" | "jpg");
    let suz = |t: &str| if t == "hepsi" { String::new() } else { format!("tur:{t} ") };
    match is {
        ["birlestir"] | ["tek", "pdf" | "dosya", "yap"] | ["tek", "pdf'te" | "pdfte" | "dosyada", "birlestir"] if tur == "pdf" => {
            Some(format!("/toplu pdf {kaynak}"))
        }
        ["tarihe" | "tarihine", "gore", "adlandir"] | ["tarihe" | "tarihine", "gore", "yeniden", "adlandir"]
        | ["cekim", "tarihine", "gore", "adlandir"] | ["cekim", "tarihine", "gore", "yeniden", "adlandir"] => {
            Some(format!("/toplu ad tarih {}{kaynak}", suz(tur)))
        }
        ["kucult"] if resim => Some(format!("/toplu resim kucult 1280 {}{kaynak}", suz(tur))),
        [n, "piksele" | "piksel" | "pikselle" | "px", "kucult"] if resim => {
            let n: u32 = n.parse().ok().filter(|n| (16..=10_000).contains(n))?;
            Some(format!("/toplu resim kucult {n} {}{kaynak}", suz(tur)))
        }
        [b, "yap" | "cevir" | "donustur"] if resim => {
            let (b, ek) = b.split_once('\'').unwrap_or((b, ""));
            // "jpg'den çevir" tersini ister.
            if matches!(ek, "den" | "dan" | "ten" | "tan") {
                return None;
            }
            let b = match b {
                "jpg" | "jpeg" | "jpgye" | "jpge" => "jpg",
                "png" | "pngye" => "png",
                _ => return None,
            };
            Some(format!("/toplu resim {b} {}{kaynak}", suz(tur)))
        }
        [.., fiil @ ("tasi" | "kopyala")] => {
            let hedef = cumle_hedefi(&v[i + j..v.len() - 1])?;
            Some(format!("/toplu {fiil} {tur} {kaynak} -> {hedef}"))
        }
        _ => None,
    }
}

type Sozler<'a> = [(&'a str, String)];

fn tam_yol(s: &str) -> bool {
    let b = s.trim_start_matches('"').as_bytes();
    b.len() > 2 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'\\' | b'/')
}

fn birlestir(v: &Sozler) -> String {
    v.iter().map(|x| x.0).collect::<Vec<_>>().join(" ").trim_matches('"').to_string()
}

/// Klasör adının yalın hali: ("indirilenler", "lerdeki" gibi ekler ayrılmış)
fn bilinen(s: &str) -> Option<(&'static str, &str)> {
    // Uzun ad önce: "belgelerim" "belgeler"den.
    [
        ("indirilenlerim", "indirilenler"), ("indirilenler", "indirilenler"), ("masaustum", "masaüstü"), ("masaustu", "masaüstü"),
        ("belgelerim", "belgeler"), ("belgeler", "belgeler"), ("resimlerim", "resimler"), ("resimler", "resimler"),
        ("videolarim", "videolar"), ("videolar", "videolar"), ("muziklerim", "müzikler"), ("muzikler", "müzikler"),
    ].iter().find_map(|(b, ad)| s.strip_prefix(b).map(|ek| (*ad, ek.trim_start_matches('\''))))
}

/// "indirilenlerdeki", "belgeler klasöründeki", "C:\a b klasöründeki", "C:\a'daki", "bu", "seçili"
fn cumle_kaynagi(v: &Sozler) -> Option<(String, usize)> {
    let ilk = v.first()?;
    if matches!(ilk.1.as_str(), "bu" | "secili" | "sectigim" | "secilen") {
        return Some(("secili".into(), 1));
    }
    if tam_yol(ilk.0) {
        for (i, (h, s)) in v.iter().enumerate() {
            if s == "klasorundeki" && i > 0 {
                return Some((birlestir(&v[..i]), i + 1));
            }
            let ek = ["'daki", "'deki", "'taki", "'teki"].iter().find(|e| s.ends_with(**e));
            if let Some(ek) = ek {
                let son = h.char_indices().rev().nth(ek.len() - 1)?.0;
                let mut bas: Vec<&str> = v[..i].iter().map(|x| x.0).collect();
                bas.push(&h[..son]);
                return Some((bas.join(" ").trim_matches('"').to_string(), i + 1));
            }
        }
        return None;
    }
    let (ad, ek) = bilinen(&ilk.1)?;
    match (ek, v.get(1).map(|x| x.1.as_str())) {
        ("deki" | "daki" | "ndeki" | "ndaki", _) => Some((ad.into(), 1)),
        ("", Some("klasorundeki")) => Some((ad.into(), 2)),
        _ => None,
    }
}

/// "pdf'leri", "zip dosyalarını", "fotoğrafları", "dosyaları" -> (süzgeç, söz sayısı)
fn cumle_nesnesi(s: &[&str]) -> Option<(&'static str, usize)> {
    let mut s = s;
    let mut n = 0;
    // "bütün pdf'leri"
    if matches!(s.first(), Some(&"butun" | &"tum")) {
        s = &s[1..];
        n = 1;
    }
    let ilk = *s.first()?;
    const UZANTI: [&str; 19] = [
        "pdf", "zip", "rar", "7z", "docx", "doc", "xlsx", "xls", "pptx", "txt", "csv", "mp3", "mp4", "png", "jpg", "exe", "word", "excel", "stl",
    ];
    let t = match ilk {
        "dosyalari" => Some("hepsi"),
        "resimleri" | "gorselleri" => Some("resim"),
        "fotograflari" => Some("fotograf"),
        "videolari" => Some("video"),
        "muzikleri" | "sarkilari" => Some("ses"),
        _ => None,
    };
    if let Some(t) = t {
        return Some((t, n + 1));
    }
    if let (Some(u), Some(&"dosyalarini")) = (UZANTI.iter().find(|u| **u == ilk), s.get(1)) {
        return Some((u, n + 2));
    }
    let (kok, ek) = UZANTI.iter().find_map(|u| ilk.strip_prefix(u).map(|e| (*u, e.trim_start_matches('\''))))?;
    matches!(ek, "leri" | "lari").then_some((kok, n + 1))
}

/// "belgelere", "D:\Arşiv klasörüne", "belgeler\Ders klasörüne", "belgelerdeki Ders klasörüne"
fn cumle_hedefi(v: &Sozler) -> Option<String> {
    let (son, bas) = v.split_last()?;
    if son.1 != "klasorune" {
        let (ad, ek) = bilinen(&son.1).filter(|_| bas.is_empty())?;
        return matches!(ek, "e" | "a" | "ne" | "na").then(|| ad.to_string());
    }
    let ilk = bas.first()?;
    if tam_yol(ilk.0) {
        return Some(birlestir(bas));
    }
    let (ad, ek) = bilinen(&ilk.1)?;
    match ek {
        "" if bas.len() == 1 => Some(ad.into()),
        _ if ek.starts_with(['\\', '/']) => Some(birlestir(bas)),
        "deki" | "daki" | "ndeki" | "ndaki" if bas.len() > 1 => {
            let alt = birlestir(&bas[1..]);
            (!alt.contains(['\\', '/'])).then(|| format!("{ad}\\{alt}"))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::kaynak::testler::{adlar, Alan};
    use super::*;
    use std::cell::RefCell;
    use std::path::MAIN_SEPARATOR as S;

    /// (sonuç, gösterilen plan)
    fn calistir(a: &Alan, arg: &str, evet: bool) -> (Result<String, String>, String) {
        let plan = RefCell::new(String::new());
        let r = isle(arg, &Ortam {
            gunluk: a.0.join("g/toplu.json"),
            onayla: &|p| {
                *plan.borrow_mut() = p.into();
                evet
            },
            iptal: &|| false,
            durum: &|_| {},
        });
        (r, plan.into_inner())
    }

    #[test]
    fn cumleler_komuta_cevrilir() {
        for (m, k) in [
            ("indirilenlerdeki pdf'leri birleştir", "/toplu pdf indirilenler"),
            ("İndirilenlerdeki PDF'leri birleştirir misin?", "/toplu pdf indirilenler"),
            (r"C:\Faturalar klasöründeki pdf'leri birleştir", r"/toplu pdf C:\Faturalar"),
            (r"C:\Yeni Faturalar'daki pdfleri tek pdf yap", r"/toplu pdf C:\Yeni Faturalar"),
            ("Bu PDF'leri birleştir", "/toplu pdf secili"),
            ("seçili pdf dosyalarını birleştir lütfen", "/toplu pdf secili"),
            ("resimlerdeki fotoğrafları tarihe göre adlandır", "/toplu ad tarih tur:fotograf resimler"),
            ("seçili dosyaları çekim tarihine göre yeniden adlandır", "/toplu ad tarih secili"),
            (r"indirilenlerdeki zip'leri D:\Arşiv klasörüne taşı", r"/toplu tasi zip indirilenler -> D:\Arşiv"),
            (r"indirilenlerdeki pdf'leri belgeler\Ders klasörüne taşı", r"/toplu tasi pdf indirilenler -> belgeler\Ders"),
            ("indirilenlerdeki pdf'leri belgelerdeki Ders Notları klasörüne kopyala", r"/toplu kopyala pdf indirilenler -> belgeler\Ders Notları"),
            ("masaüstündeki bütün videoları videolara taşı", "/toplu tasi video masaüstü -> videolar"),
            ("indirilenler klasöründeki dosyaları masaüstüne kopyala", "/toplu kopyala hepsi indirilenler -> masaüstü"),
            ("masaüstündeki resimleri 1280 piksele küçült", "/toplu resim kucult 1280 tur:resim masaüstü"),
            ("bu resimleri küçült", "/toplu resim kucult 1280 tur:resim secili"),
            ("masaüstündeki png'leri jpg'ye çevir", "/toplu resim jpg tur:png masaüstü"),
            ("toplu işi geri al", "/toplu geri"),
            ("Son toplu işlemi geri al.", "/toplu geri"),
        ] {
            assert_eq!(cumle(m).as_deref(), Some(k), "{m}");
        }
    }

    #[test]
    fn belirsiz_cumleler_birakilir() {
        for m in [
            "pdf'leri birleştir", "indirilenleri düzenle", "bu dosyayı taşı", "indirilenlerdeki pdf'leri sil", "indirilenlerdeki pdf'leri birleştirme",
            "indirilenlerdeki pdf'leri birleştir ve ahmet'e gönder", "indirilenlerdeki resimleri birleştir", "indirilenlerdeki pdf'leri taşı",
            "indirilenlerdeki pdf'leri oraya taşı", "indirilenlerdeki pdf'leri Ders klasörüne taşı", "indirilenlerdeki pdf'leri küçült",
            "bu resmi küçült", "bu resimleri paylaş", "resimlerdeki fotoğrafları göster", "bu pdf'leri özetle", "geri al", "son düzenlemeyi geri al",
            "masaüstündeki resimleri 5 piksele küçült", r"C:\Faturalar pdf'leri birleştir", "bu", "", "/toplu geri", "bu şarkıları çal",
            "masaüstündeki resimleri jpg'den çevir", "bu resimleri png'den dönüştür", r"C:\Eski -> Yeni klasöründeki pdf'leri birleştir",
            "belgelerdeki dosyaları belgelerdeki a\\b klasörüne taşı", "bu pencereleri birleştir", "bu dosyaları birleştir",
        ] {
            assert_eq!(cumle(m), None, "{m}");
        }
    }

    #[test]
    fn komut_ayristirma() {
        assert_eq!(ok_ayir(r#"tasi "a->b" x -> D:\y"#), (r#"tasi "a->b" x"#, Some(r"D:\y")));
        assert_eq!(ok_ayir("a → b"), ("a", Some("b")));
        assert_eq!(soz_al(r#" "Tatil " C:\a b"#), ("Tatil ".into(), r"C:\a b"));
        assert_eq!(soz_al(r#"ad:"iki söz" k"#), ("ad:iki söz".into(), "k"));
        let a = Alan::yeni("ayristir");
        for k in ["", "yardım", "ad", "ad baska x", "resim don x"] {
            assert!(calistir(&a, k, true).0.unwrap().starts_with("Kullanım"), "{k}");
        }
        for k in ["pdf", "tasi pdf indirilenler", r"ad tarih C:\Windows", r"tasi hepsi C:\ -> D:\x", "pdf bol 0 a.pdf", "geri"] {
            assert!(calistir(&a, k, true).0.is_err(), "{k}");
        }
    }

    #[test]
    fn tasima_plani_onay_ve_geri_alma() {
        let a = Alan::yeni("tasikomut");
        for x in ["k/a.pdf", "k/b.pdf", "k/c.txt", "h/a.pdf"] {
            a.yaz(x, x);
        }
        let d = a.0.display();
        let k = format!("/toplu tasi pdf {d}{S}k -> {d}{S}h");
        let (r, plan) = calistir(&a, &k, false);
        assert_eq!(r.unwrap(), VAZGECILDI);
        assert!(plan.contains("2 dosya") && plan.contains("a.pdf -> a_1.pdf (aynı ad var)"), "{plan}");
        assert_eq!(adlar(&a.0.join("k")).len(), 3);
        assert!(calistir(&a, &k, true).0.unwrap().starts_with("2 dosya taşındı"));
        assert_eq!([a.oku("h/a.pdf"), a.oku("h/a_1.pdf"), a.oku("h/b.pdf")], ["h/a.pdf", "k/a.pdf", "k/b.pdf"]);
        assert!(calistir(&a, "geri", true).1.contains("2 dosya eski yerine"));
        assert_eq!((adlar(&a.0.join("k")), adlar(&a.0.join("h"))), (vec!["a.pdf".into(), "b.pdf".into(), "c.txt".into()], vec!["a.pdf".to_string()]));

        // Kopyalama yeni klasör açar, ikinci kez aynı dosyayı çoğaltmaz, geri alınca klasör de gider.
        let k = format!("kopyala hepsi ad:B {d}{S}k -> {d}{S}yeni");
        assert!(calistir(&a, &k, true).0.unwrap().starts_with("1 dosya kopyalandı"));
        assert!(calistir(&a, &k, true).0.unwrap().contains("zaten var"));
        calistir(&a, "geri", true).0.unwrap();
        assert_eq!(adlar(&a.0), ["g", "h", "k"]);
        // Üst klasörü olmayan hedef kurulmaz; aynı klasöre taşınmaz.
        assert!(calistir(&a, &format!("tasi hepsi {d}{S}k -> {d}{S}x{S}y"), true).0.is_err());
        assert!(calistir(&a, &format!("tasi hepsi {d}{S}k -> {d}{S}{}{S}", if cfg!(target_os = "linux") { "k" } else { "K" }), true).0.is_err());
    }

    #[test]
    fn onay_beklerken_degisen_dosya_atlanir() {
        let a = Alan::yeni("degisen");
        a.yaz("k/IMG_1.jpg", "1");
        a.yaz("k/IMG_2.jpg", "2");
        let kom = format!(r#"ad degistir "IMG_" "Tatil " {}{S}k"#, a.0.display());
        let r = isle(&kom, &Ortam {
            gunluk: a.0.join("g/toplu.json"),
            onayla: &|_| {
                a.yaz("k/IMG_1.jpg", "değişti");
                true
            },
            iptal: &|| false,
            durum: &|_| {},
        }).unwrap();
        assert!(r.starts_with("1 dosya") && r.contains("plandan sonra değişti"), "{r}");
        assert_eq!(adlar(&a.0.join("k")), ["IMG_1.jpg", "Tatil 2.jpg"]);
    }

    #[test]
    fn pdf_komutlari() {
        let a = Alan::yeni("pdfkomut");
        for (ad, m) in [("k/10.pdf", vec!["on"]), ("k/2.pdf", vec!["iki", "ikibucuk"]), ("k/1.pdf", vec!["bir"])] {
            std::fs::create_dir_all(a.0.join("k")).unwrap();
            pdf::tests::pdf(&a, ad, &m);
        }
        let d = a.0.join("k");
        let k = format!("pdf {}", d.display());
        let (r, plan) = calistir(&a, &k, true);
        assert!(r.as_ref().unwrap().contains("4 sayfa"), "{r:?}");
        assert!(plan.contains("1. 1.pdf (1 sayfa)\n2. 2.pdf (2 sayfa)\n3. 10.pdf (1 sayfa)"), "{plan}");
        assert_eq!(pdf::tests::metin(&d.join("Birleşik.pdf")), ["bir", "iki", "ikibucuk", "on"]);
        // İkinci kez: önceki sonuç girmez, üstüne yazılmaz.
        assert!(calistir(&a, &k, true).1.contains("önceki birleştirmenin sonucu"));
        assert_eq!(pdf::tests::metin(&d.join("Birleşik_1.pdf")).len(), 4);
        // Verilen sıra korunur, ad verilebilir.
        let k = format!(r#"pdf "{0}{S}10.pdf" "{0}{S}1.pdf" -> son hal"#, d.display());
        calistir(&a, &k, true).0.unwrap();
        assert_eq!(pdf::tests::metin(&d.join("son hal.pdf")), ["on", "bir"]);
        calistir(&a, &format!("pdf ayir 2 {}{S}2.pdf", d.display()), true).0.unwrap();
        assert_eq!(pdf::tests::metin(&d.join("2 (sayfa 2).pdf")), ["ikibucuk"]);
        // Ayıklanamayan içerik planda söylenir, ayıklanabilen söylenmez.
        pdf::tests::pdf(&a, "g.pdf", &["bir) Bilinmez (", "iki"]);
        let g = |k: &str| calistir(&a, &format!("pdf {k} {}", a.0.join("g.pdf").display()), false).1;
        assert!(g("ayir 1").contains("gizli kalabilir") && g("bol 1").contains("gizli kalabilir"));
        assert!(!g("ayir 2").contains("gizli kalabilir") && !g("ayir 1-2").contains("gizli kalabilir"));
        calistir(&a, &format!("pdf bol 2 {}{S}Birleşik.pdf", d.display()), true).0.unwrap();
        assert_eq!(adlar(&d.join("Birleşik bölünmüş")), ["Birleşik 1-2.pdf", "Birleşik 3-4.pdf"]);
        for _ in 0..5 {
            calistir(&a, "geri", true).0.unwrap();
        }
        assert_eq!(adlar(&d), ["1.pdf", "10.pdf", "2.pdf"]);
        // Bozuk dosya sormadan durdurur, yarım çıktı kalmaz.
        a.yaz("k/3.pdf", "%PDF-1.4 bozuk");
        let (r, plan) = calistir(&a, &format!("pdf {}", d.display()), true);
        assert!(r.unwrap_err().contains("`3.pdf`") && plan.is_empty());
        assert_eq!(adlar(&d).len(), 4);
    }

    #[test]
    #[cfg(windows)]
    fn resim_komutu() {
        let a = Alan::yeni("resim");
        // 40x20, 24 bit BMP
        let bmp = |en: u32, boy: u32| {
            let veri = vec![90u8; (en * 3).div_ceil(4) as usize * 4 * boy as usize];
            let mut b = b"BM".to_vec();
            for x in [54 + veri.len() as u32, 0, 54, 40, en, boy, 1 | 24 << 16, 0, veri.len() as u32, 0, 0, 0, 0] {
                b.extend(x.to_le_bytes());
            }
            b.extend(veri);
            b
        };
        let x = a.yaz("k/x.bmp", bmp(40, 20));
        a.yaz("k/ufak.bmp", bmp(10, 10));
        a.yaz("k/not.txt", "x");
        let d = a.0.join("k");
        let r = calistir(&a, &format!("resim jpg {}", d.display()), true).0.unwrap();
        assert!(r.starts_with("2 dosya"), "{r}");
        // EXIF'i (yön ve tarih) olan fotoğraf küçülünce de onu taşır.
        let jpg = std::fs::read(d.join("JPG/x.jpg")).unwrap();
        let e = adlandir::tests::exifli("2024:05:03 14:30:12", true);
        let mut foto = e[..e.len() - 2].to_vec();
        foto.extend(&jpg[2..]);
        a.yaz("k/foto.jpg", foto);
        let (r, plan) = calistir(&a, &format!("resim kucult 16 {}", d.display()), true);
        let r = r.unwrap();
        assert!(plan.contains("3 resim") && r.starts_with("2 dosya") && r.contains("1 resim zaten küçüktü"), "{plan}\n{r}");
        assert_eq!(adlar(&d.join("Küçük 16")), ["foto.jpg", "x.bmp"]);
        assert_eq!(adlandir::cekim_ani(&d.join("Küçük 16/foto.jpg")), Some((2024, 5, 3, 14, 30, 12)));
        let s = crate::gorsel::donustur(&d.join("Küçük 16/foto.jpg"), "png", None).unwrap();
        assert_eq!(s.eski, (16, 8));
        assert_eq!(std::fs::read(&x).unwrap(), bmp(40, 20));
        calistir(&a, "geri", true).0.unwrap();
        calistir(&a, "geri", true).0.unwrap();
        assert_eq!(adlar(&d), ["foto.jpg", "not.txt", "ufak.bmp", "x.bmp"]);
    }

    #[test]
    fn pdf_kaynak_yalniz_suzgecle_paniklemez_ve_bol_hedefi_reddeder() {
        assert!(pdf_kaynak("ad:fatura").unwrap_err().contains("Hangi PDF"));
        let a = Alan::yeni("pdfhedef");
        let o = Ortam { onayla: &|_| true, durum: &|_| {}, iptal: &|| false, gunluk: a.0.join("g.json") };
        assert!(pdf_isle("bol 2 a.pdf -> b.pdf", Some("b.pdf"), &o).unwrap_err().contains("-> hedef"));
    }
}
