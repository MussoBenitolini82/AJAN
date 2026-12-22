//! Toplu işin dosyaları: hangi klasör, hangi dosyalar, hangi sırayla.
use crate::araclar::{dokunulmaz, kategori_bul, klasor_coz, tirnak_temizle};
use guvenlik::fold;
use std::cmp::Ordering;
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

pub const EN_COK: usize = 2000;

#[derive(Debug, Clone, PartialEq)]
pub struct Dosya {
    pub yol: PathBuf,
    pub boyut: u64,
    /// Değişiklik anı, 1970'ten beri nanosaniye.
    pub degisim: u64,
}

impl Dosya {
    pub fn oku(yol: &Path) -> std::io::Result<Self> {
        let m = std::fs::symlink_metadata(yol)?;
        if !m.is_file() {
            return Err(std::io::ErrorKind::InvalidInput.into());
        }
        let degisim = m.modified()?.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
        Ok(Self { yol: yol.to_path_buf(), boyut: m.len(), degisim })
    }
    pub fn ad(&self) -> &str {
        ad(&self.yol)
    }
    /// Plan gösterildikten sonra değişmediyse `true`.
    pub fn ayni_mi(&self) -> bool {
        Self::oku(&self.yol).is_ok_and(|d| d == *self)
    }
}

pub fn ad(p: &Path) -> &str {
    p.file_name().and_then(|a| a.to_str()).unwrap_or("?")
}

/// Hangi dosyalar? Boş süzgeç hepsini alır.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Suzgec {
    uzantilar: Vec<String>,
    kategori: Option<&'static str>,
    parca: Option<String>,
}

impl Suzgec {
    /// "pdf", ".zip,rar", "fotograf", "hepsi"
    pub fn tur(&mut self, s: &str) -> Result<(), String> {
        let f = fold(s);
        let liste = |l: &str| l.split(' ').map(String::from).collect::<Vec<_>>();
        match f.as_str() {
            "hepsi" | "dosya" | "dosyalar" => {}
            "resim" | "resimler" | "gorsel" | "gorseller" => self.kategori = Some("Görseller"),
            "video" | "videolar" => self.kategori = Some("Video"),
            "belge" | "belgeler" => self.kategori = Some("Belgeler"),
            "arsiv" | "arsivler" => self.kategori = Some("Arşivler"),
            "ses" | "muzik" | "muzikler" | "sarki" | "sarkilar" => self.kategori = Some("Ses"),
            "foto" | "fotograf" | "fotograflar" => self.uzantilar = liste("jpg jpeg jfif png heic heif webp dng cr2 cr3 nef arw"),
            "word" => self.uzantilar = liste("doc docx"),
            "excel" => self.uzantilar = liste("xls xlsx xlsm"),
            "powerpoint" | "sunum" | "sunumlar" => self.uzantilar = liste("ppt pptx"),
            _ => {
                for u in f.split(',').map(|u| u.trim().trim_start_matches("*.").trim_start_matches('.')) {
                    if u.is_empty() || u.len() > 10 || !u.bytes().all(|b| b.is_ascii_alphanumeric()) {
                        return Err(format!("`{s}` bir dosya türü değil. Örnek: pdf, zip, resim, video, hepsi."));
                    }
                    self.uzantilar.push(u.into());
                }
            }
        }
        Ok(())
    }
    pub fn parca(&mut self, s: &str) {
        self.parca = Some(fold(s)).filter(|p| !p.is_empty());
    }
    fn uyar(&self, yol: &Path) -> bool {
        let u = yol.extension().and_then(|u| u.to_str()).unwrap_or("").to_ascii_lowercase();
        (self.uzantilar.is_empty() || self.uzantilar.contains(&u))
            && self.kategori.is_none_or(|k| kategori_bul(&u) == k)
            && self.parca.as_ref().is_none_or(|p| yol.file_stem().is_some_and(|a| fold(&a.to_string_lossy()).contains(p)))
    }
}

#[derive(Debug)]
pub struct Kaynak {
    pub klasor: PathBuf,
    pub dosyalar: Vec<Dosya>,
}

/// `secili` ya da klasör; yalnız üst düzey dosyalar, doğal sırayla.
pub fn bul(arg: &str, suzgec: &Suzgec) -> Result<Kaynak, String> {
    if secili_mi(arg) {
        let yollar = super::gezgin::secili_dosyalar()?;
        let klasor = yollar[0].parent().map(Path::to_path_buf).unwrap_or_default();
        if yollar.iter().any(|y| y.parent() != Some(&klasor)) {
            return Err("Seçili dosyalar farklı klasörlerde; tek klasörden seç.".into());
        }
        sistem_degil(&klasor)?;
        return Ok(Kaynak { dosyalar: ele(yollar, suzgec)?, klasor });
    }
    let klasor = klasor_yolu(arg)?;
    if !klasor.is_dir() {
        return Err(format!("Klasör bulunamadı: `{}`", klasor.display()));
    }
    sistem_degil(&klasor)?;
    listele(&klasor, suzgec)
}

pub fn listele(klasor: &Path, suzgec: &Suzgec) -> Result<Kaynak, String> {
    let okunamadi = |e| format!("Klasör okunamadı (`{}`): {e}", klasor.display());
    let mut yollar = Vec::new();
    for g in std::fs::read_dir(klasor).map_err(okunamadi)? {
        let g = g.map_err(okunamadi)?;
        if g.file_type().is_ok_and(|t| t.is_file()) {
            yollar.push(g.path());
        }
    }
    Ok(Kaynak { klasor: klasor.to_path_buf(), dosyalar: ele(yollar, suzgec)? })
}

fn ele(yollar: Vec<PathBuf>, suzgec: &Suzgec) -> Result<Vec<Dosya>, String> {
    let mut d: Vec<Dosya> =
        yollar.into_iter().filter(|y| suzgec.uyar(y) && !dokunulmaz(y)).filter_map(|y| Dosya::oku(&y).ok()).collect();
    if d.len() > EN_COK {
        return Err(format!("Bir seferde en çok {EN_COK} dosya; burada {} tane var. Türe ya da ada göre daralt.", d.len()));
    }
    d.sort_by(|a, b| dogal_sira(a.ad(), b.ad()));
    Ok(d)
}

pub fn secili_mi(arg: &str) -> bool {
    matches!(fold(arg).as_str(), "secili" | "secililer" | "secilenler")
}

/// "belgeler\Ders", "masaüstü" ya da tam yol. Klasör henüz olmayabilir.
pub fn klasor_yolu(arg: &str) -> Result<PathBuf, String> {
    let arg = tirnak_temizle(arg);
    if arg.is_empty() {
        return Err("Hangi klasör? Örnek: indirilenler, masaüstü ya da `C:\\Faturalar`.".into());
    }
    let p = Path::new(arg);
    let yasak_onek = p.components().any(|c| match c {
        Component::Prefix(pr) => match pr.kind() {
            std::path::Prefix::Verbatim(_)
            | std::path::Prefix::VerbatimUNC(..)
            | std::path::Prefix::VerbatimDisk(_)
            | std::path::Prefix::DeviceNS(_) => true,
            std::path::Prefix::UNC(sunucu, _) => sunucu == "?" || sunucu == ".",
            _ => false,
        },
        _ => false,
    });
    if p.components().any(|c| c == Component::ParentDir)
        || yasak_onek
        || arg.starts_with(r"\\?")
        || arg.starts_with(r"\\.")
        || arg.starts_with("//?")
        || arg.starts_with("//.")
    {
        return Err(format!("Bu yol kullanılamaz: `{arg}`"));
    }
    if p.is_absolute() {
        // `C:/a/` -> `C:\a`
        return Ok(p.components().collect());
    }
    match arg.split_once(['\\', '/']) {
        Some((kok, alt)) if !kok.is_empty() => {
            let alt = Path::new(alt);
            if !alt.components().all(|c| matches!(c, Component::Normal(_))) {
                return Err(format!("Bu yol kullanılamaz: `{arg}`"));
            }
            Ok(klasor_coz(kok)?.join(alt).components().collect())
        }
        _ => klasor_coz(arg),
    }
}

/// Windows, programlar, AppData ve sürücü kökü toplu işe kapalıdır.
pub fn sistem_degil(klasor: &Path) -> Result<(), String> {
    // Bağlantı (junction) üzerinden de girilmesin: var olan en yakın üst klasörün gerçek yolu.
    let gercek = klasor.ancestors().find_map(|a| {
        let g = std::fs::canonicalize(a).ok()?;
        Some(g.join(klasor.strip_prefix(a).ok()?))
    });
    if sistem_mi(klasor) || gercek.is_some_and(|g| sistem_mi(&g)) {
        return Err(format!("`{}` sistem klasörü ya da sürücü kökü; burada toplu iş yapmıyorum.", klasor.display()));
    }
    Ok(())
}

fn sistem_mi(p: &Path) -> bool {
    let adlar: Vec<String> = p
        .components()
        .filter_map(|c| if let Component::Normal(a) = c { Some(a.to_string_lossy().trim_end_matches(['.', ' ']).to_lowercase()) } else { None })
        .collect();
    let Some(ilk) = adlar.first() else { return true };
    let ortam = ["SystemRoot", "ProgramFiles", "ProgramFiles(x86)", "ProgramData"].iter().any(|o| {
        std::env::var_os(o).is_some_and(|k| {
            let duz = |p: &Path| p.to_string_lossy().trim_start_matches(r"\\?\").to_lowercase();
            Path::new(&duz(p)).starts_with(duz(Path::new(&k)))
        })
    });
    ortam
        || matches!(
            ilk.as_str(),
            "windows" | "windows.old" | "program files" | "program files (x86)" | "programdata" | "$recycle.bin"
                | "system volume information" | "recovery" | "$windows.~bt" | "progra~1" | "progra~2" | "system" | "library" | "usr" | "bin" | "etc"
        )
        || (adlar.len() == 1 && (ilk == "users" || ilk == "home"))
        || adlar.iter().any(|a| a == "appdata")
}

/// "2" < "10", büyük/küçük harf ve Türkçe harf farkı gözetmeden.
pub fn dogal_sira(a: &str, b: &str) -> Ordering {
    let (fa, fb) = (fold(a), fold(b));
    let (mut x, mut y) = (fa.as_str(), fb.as_str());
    let rakam = |s: &str| s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
    loop {
        let (i, j) = (rakam(x), rakam(y));
        if i > 0 && j > 0 {
            let (n, m) = (x[..i].trim_start_matches('0'), y[..j].trim_start_matches('0'));
            let s = n.len().cmp(&m.len()).then_with(|| n.cmp(m));
            if s != Ordering::Equal {
                return s;
            }
            (x, y) = (&x[i..], &y[j..]);
            continue;
        }
        let (mut cx, mut cy) = (x.chars(), y.chars());
        match (cx.next(), cy.next()) {
            (None, None) => return a.cmp(b),
            (p, q) if p != q => return p.cmp(&q),
            _ => (x, y) = (cx.as_str(), cy.as_str()),
        }
    }
}

pub fn boyut_yaz(b: u64) -> String {
    let (d, birim) = match b {
        0..=1023 => return format!("{b} bayt"),
        1024..=1_048_575 => (1024.0, "KB"),
        1_048_576..=1_073_741_823 => (1_048_576.0, "MB"),
        _ => (1_073_741_824.0, "GB"),
    };
    format!("{:.1} {birim}", b as f64 / d).replace('.', ",")
}

#[cfg(test)]
pub mod testler {
    use std::path::{Path, PathBuf};

    /// Geçici klasör AppData altındadır, o da toplu işe kapalıdır; veri derleme klasörüne konur.
    pub struct Alan(pub PathBuf);
    impl Alan {
        pub fn yeni(ad: &str) -> Self {
            let d = std::env::current_exe().unwrap().parent().unwrap().join(format!("toplu-test-{}-{ad}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(&d).unwrap();
            Self(d)
        }
        pub fn yaz(&self, ad: &str, icerik: impl AsRef<[u8]>) -> PathBuf {
            let y = self.0.join(ad);
            std::fs::create_dir_all(y.parent().unwrap()).unwrap();
            std::fs::write(&y, icerik).unwrap();
            y
        }
        pub fn oku(&self, ad: &str) -> String {
            std::fs::read_to_string(self.0.join(ad)).unwrap_or_else(|e| format!("<{ad}: {e}>"))
        }
    }
    impl Drop for Alan {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    pub fn adlar(d: &Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(d).unwrap().map(|g| g.unwrap().file_name().into_string().unwrap()).collect();
        v.sort();
        v
    }
}

#[cfg(test)]
mod tests {
    use super::testler::Alan;
    use super::*;

    #[test]
    fn dogal_siralama() {
        let mut v = vec!["Ders 10.pdf", "ders 2.pdf", "Ders 1.pdf", "çizim.pdf", "a01.pdf", "a1.pdf", "a.pdf"];
        v.sort_by(|a, b| dogal_sira(a, b));
        assert_eq!(v, ["a.pdf", "a01.pdf", "a1.pdf", "çizim.pdf", "Ders 1.pdf", "ders 2.pdf", "Ders 10.pdf"]);
    }

    #[test]
    fn dokunulmayanlar_listeye_girmez() {
        let a = Alan::yeni("liste");
        for ad in ["a.pdf", "b.PDF", "c.txt", ".gizli.pdf", "~$d.docx", "k.lnk", "yari.crdownload", "~ajan-1-2.tmp", "desktop.ini", "alt/x.pdf"] {
            a.yaz(ad, "x");
        }
        let mut s = Suzgec::default();
        let ad = |s: &Suzgec| listele(&a.0, s).unwrap().dosyalar.iter().map(|d| d.ad().to_string()).collect::<Vec<_>>();
        assert_eq!(ad(&s), ["a.pdf", "b.PDF", "c.txt"]);
        s.tur("pdf").unwrap();
        assert_eq!(ad(&s), ["a.pdf", "b.PDF"]);
        s.parca("B");
        assert_eq!(ad(&s), ["b.PDF"]);
        assert!(Suzgec::default().tur("../x").is_err());
    }

    #[test]
    #[cfg(windows)]
    fn sistem_klasorleri_reddedilir() {
        for p in [
            r"C:\", r"D:\", r"C:\Windows", r"C:\WINDOWS\System32", r"c:\program files\x", r"C:\Program Files (x86)", r"C:\ProgramData\a",
            r"C:\Users", r"C:\Users\a\AppData\Local\b", r"\\?\C:\Windows", r"C:\Windows.\x", r"C:\PROGRA~1\x",
        ] {
            assert!(sistem_degil(Path::new(p)).is_err(), "{p}");
        }
        for p in [r"D:\Arşiv", r"C:\Users\a\Downloads", r"C:\Faturalar", r"D:\Windows notları"] {
            assert!(!sistem_mi(Path::new(p)), "{p}");
        }
        for p in [
            r"C:\a\..\Windows", r"\\?\C:\x", r"\\.\C:\x", "//?/C:/Windows", "//./GLOBALROOT/x", r"belgeler\..\x", "", "yokboyleklasor",
        ] {
            assert!(klasor_yolu(p).is_err(), "{p}");
        }
        assert_eq!(klasor_yolu("\"D:/a b/\"").unwrap(), Path::new(r"D:\a b"));
    }
}
