//! Yerel dosya ve görsel araçları (`/duzenle`, `/gorsel`).
//! Tamamen deterministiktir; model çağrısı yapmaz.
//!
//! - `/duzenle [onizle|geri-al] <klasor>`: Klasördeki üst düzey dosyaları uzantıya göre
//!   kategorize eder, isim çakışmalarını `_1`, `_2` ile önler ve geri alınabilir günlük
//!   (`%LOCALAPPDATA%\Ajan\son_duzenleme.json`) tutar.
//! - `/gorsel <png|jpg|kucult> <dosya> [genislik]`: Windows `.NET System.Drawing` ile
//!   gizli PowerShell (`CREATE_NO_WINDOW`) üzerinden dönüştürme veya orantılı yeniden boyutlandırma yapar.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[cfg(windows)]
use std::os::windows::fs::MetadataExt;
#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
#[cfg(windows)]
const FILE_ATTRIBUTE_HIDDEN: u32 = 0x0000_0002;
#[cfg(windows)]
const FILE_ATTRIBUTE_SYSTEM: u32 = 0x0000_0004;

const VARSAYILAN_GENISLIK: u32 = 1280;
const MAKS_GENISLIK: u32 = 16384;

const DUZENLE_KULLANIM: &str = "Kullanım:\n\
  `/duzenle <klasor>` — Üst düzey dosyaları kategorilere ayırır (geri alınabilir)\n\
  `/duzenle onizle <klasor>` — Taşımadan önizleme gösterir\n\
  `/duzenle geri-al` — Son düzenlemeyi geri alır";

const GORSEL_KULLANIM: &str = "Kullanım:\n\
  `/gorsel png <dosya>` — PNG'ye dönüştürür\n\
  `/gorsel jpg <dosya>` — JPG'ye dönüştürür\n\
  `/gorsel kucult <dosya> [genislik]` — Orantılı küçültür (varsayılan: 1280 px)";

/// Dosya uzantısını kategori klasörü adına eşler.
pub fn kategori_bul(uzanti: &str) -> &'static str {
    let ext = uzanti.trim().trim_start_matches('.').to_ascii_lowercase();
    match ext.as_str() {
        "jpg" | "jpeg" | "png" | "gif" | "bmp" | "webp" | "svg" | "ico" | "tiff" | "tif"
        | "heic" | "heif" | "avif" | "raw" | "psd" => "Görseller",

        "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "txt" | "md" | "rtf"
        | "odt" | "ods" | "odp" | "csv" | "epub" | "pages" | "numbers" | "key" => "Belgeler",

        "zip" | "rar" | "7z" | "tar" | "gz" | "bz2" | "xz" | "tgz" | "iso" | "cab" | "zst" => {
            "Arşivler"
        }

        "rs" | "py" | "js" | "ts" | "jsx" | "tsx" | "c" | "h" | "cpp" | "hpp" | "cc" | "cs"
        | "java" | "go" | "rb" | "php" | "html" | "htm" | "css" | "scss" | "json" | "toml"
        | "yaml" | "yml" | "xml" | "sql" | "sh" | "bat" | "cmd" | "ps1" | "lua" | "swift"
        | "kt" | "dart" | "vue" | "svelte" => "Kod",

        "mp4" | "mkv" | "avi" | "mov" | "wmv" | "flv" | "webm" | "m4v" | "mpeg" | "mpg"
        | "3gp" => "Video",

        "mp3" | "wav" | "flac" | "aac" | "ogg" | "m4a" | "wma" | "opus" | "aiff" | "mid"
        | "midi" => "Ses",

        _ => "Diğer",
    }
}

/// `%LOCALAPPDATA%\Ajan\son_duzenleme.json` yolunu döndürür.
fn gunluk_yolu() -> Result<PathBuf, String> {
    let base = crate::veri_klasoru_yolu()
        .ok_or_else(|| "Uygulama veri klasörü bulunamadı.".to_string())?;
    Ok(base.join("Ajan").join("son_duzenleme.json"))
}

fn tirnak_temizle(s: &str) -> &str {
    let t = s.trim();
    if t.len() >= 2
        && ((t.starts_with('"') && t.ends_with('"'))
            || (t.starts_with('\'') && t.ends_with('\'')))
    {
        &t[1..t.len() - 1]
    } else {
        t
    }
}

fn gizli_veya_sistem_mi(yol: &Path) -> bool {
    let ad = match yol.file_name().and_then(|n| n.to_str()) {
        Some(a) => a,
        None => return true,
    };
    let low = ad.to_ascii_lowercase();
    if ad.starts_with('.')
        || ad.starts_with("~$")
        || low == "desktop.ini"
        || low == "thumbs.db"
        || low == "ntuser.dat"
    {
        return true;
    }

    #[cfg(windows)]
    {
        if let Ok(meta) = fs::symlink_metadata(yol) {
            let attrs = meta.file_attributes();
            if (attrs & (FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM)) != 0 {
                return true;
            }
        }
    }

    false
}

/// Hedef klasörde isim çakışması varsa `_1`, `_2`, ... ekleyerek güvenli hedef yol üretir.
fn benzersiz_hedef_yol(hedef_klasor: &Path, dosya_adi: &str, ayrilanlar: &HashSet<PathBuf>) -> PathBuf {
    let ilk = hedef_klasor.join(dosya_adi);
    if !ilk.exists() && !ayrilanlar.contains(&ilk) {
        return ilk;
    }

    let p = Path::new(dosya_adi);
    let stem = p
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(dosya_adi);
    let ext = p.extension().and_then(|e| e.to_str());

    let mut i = 1u32;
    loop {
        let aday_ad = match ext {
            Some(e) if !e.is_empty() => format!("{stem}_{i}.{e}"),
            _ => format!("{stem}_{i}"),
        };
        let aday = hedef_klasor.join(aday_ad);
        if !aday.exists() && !ayrilanlar.contains(&aday) {
            return aday;
        }
        i += 1;
    }
}

/// `/duzenle` komut metnini işler.
pub fn duzenle_komut_isle(arg: &str) -> String {
    let mut trim = arg.trim();
    if let Some((ilk, kalan)) = trim.split_once(char::is_whitespace) {
        let ilk_low = ilk.to_lowercase();
        if ilk_low == "/duzenle" || ilk_low == "/düzenle" {
            trim = kalan.trim();
        }
    } else {
        let low = trim.to_lowercase();
        if low == "/duzenle" || low == "/düzenle" {
            trim = "";
        }
    }
    if trim.is_empty() {
        return DUZENLE_KULLANIM.into();
    }
    let low = trim.to_lowercase();
    if low == "yardim" || low == "yardım" || low == "-h" || low == "--help" {
        return DUZENLE_KULLANIM.into();
    }
    if low == "geri-al" || low == "gerial" || low == "geri al" {
        return match son_duzenlemeyi_geri_al() {
            Ok(m) => m,
            Err(e) => format!("Geri alma hatası: {e}"),
        };
    }

    let (onizle, ham_yol) = if let Some((ilk, kalan)) = trim.split_once(char::is_whitespace) {
        let ilk_low = ilk.to_lowercase();
        if ilk_low == "onizle" || ilk_low == "önizle" {
            (true, kalan)
        } else {
            (false, trim)
        }
    } else if low == "onizle" || low == "önizle" {
        return "Önizleme için klasör yolu gerekli. Örnek: `/duzenle onizle C:\\Users\\Kullanici\\Downloads`".into();
    } else {
        (false, trim)
    };

    let yol_str = tirnak_temizle(ham_yol);
    if yol_str.is_empty() {
        return DUZENLE_KULLANIM.into();
    }

    match klasor_duzenle(Path::new(yol_str), onizle) {
        Ok(m) => m,
        Err(e) => format!("Düzenleme hatası: {e}"),
    }
}

/// Belirtilen klasördeki üst düzey dosyaları uzantılarına göre kategorilere ayırır.
/// `onizle == true` ise hiçbir dosya taşımaz, yalnızca planı döndürür.
pub fn klasor_duzenle(klasor: &Path, onizle: bool) -> Result<String, String> {
    let gunluk = gunluk_yolu()?;
    klasor_duzenle_gunlukle(klasor, onizle, &gunluk)
}

fn klasor_duzenle_gunlukle(klasor: &Path, onizle: bool, gunluk: &Path) -> Result<String, String> {
    if !klasor.exists() {
        return Err(format!("Klasör bulunamadı: `{}`", klasor.display()));
    }
    if !klasor.is_dir() {
        return Err(format!("Belirtilen yol bir klasör değil: `{}`", klasor.display()));
    }

    let mut dosyalar: Vec<PathBuf> = Vec::new();
    let okuma = fs::read_dir(klasor)
        .map_err(|e| format!("Klasör okunamadı (`{}`): {e}", klasor.display()))?;

    for girdi in okuma {
        let girdi = girdi.map_err(|e| format!("Klasör girdisi okunamadı: {e}"))?;
        let yol = girdi.path();
        let ft = girdi
            .file_type()
            .map_err(|e| format!("Dosya türü okunamadı (`{}`): {e}", yol.display()))?;
        // Alt klasörlere ve sembolik bağlantılara dokunma.
        if !ft.is_file() {
            continue;
        }
        if gizli_veya_sistem_mi(&yol) {
            continue;
        }
        dosyalar.push(yol);
    }

    dosyalar.sort();

    if dosyalar.is_empty() {
        return Ok(format!(
            "Düzenlenecek üst düzey dosya bulunamadı: `{}`",
            klasor.display()
        ));
    }

    let mut plan: Vec<(PathBuf, PathBuf, &'static str)> = Vec::with_capacity(dosyalar.len());
    let mut ayrilanlar: HashSet<PathBuf> = HashSet::new();

    for eski in dosyalar {
        let dosya_adi = match eski.file_name().and_then(|n| n.to_str()) {
            Some(a) => a,
            None => continue,
        };
        let uzanti = eski.extension().and_then(|e| e.to_str()).unwrap_or("");
        let kategori = kategori_bul(uzanti);
        let hedef_klasor = klasor.join(kategori);
        let yeni = benzersiz_hedef_yol(&hedef_klasor, dosya_adi, &ayrilanlar);
        ayrilanlar.insert(yeni.clone());
        plan.push((eski, yeni, kategori));
    }

    if onizle {
        let mut gruplar: BTreeMap<&'static str, Vec<String>> = BTreeMap::new();
        for (eski, yeni, kat) in &plan {
            let eski_ad = eski.file_name().and_then(|n| n.to_str()).unwrap_or("?");
            let yeni_ad = yeni.file_name().and_then(|n| n.to_str()).unwrap_or("?");
            let satir = if eski_ad == yeni_ad {
                eski_ad.to_string()
            } else {
                format!("{eski_ad} -> {yeni_ad}")
            };
            gruplar.entry(*kat).or_default().push(satir);
        }

        let mut cikti = format!(
            "**Önizleme (hiçbir dosya taşınmadı):** `{}` ({} dosya)\n",
            klasor.display(),
            plan.len()
        );
        for (kat, liste) in gruplar {
            cikti.push_str(&format!("\n- **{kat}** ({}): ", liste.len()));
            let gosterilen: Vec<&str> = liste.iter().take(8).map(String::as_str).collect();
            cikti.push_str(&gosterilen.join(", "));
            if liste.len() > 8 {
                cikti.push_str(&format!(" (+{} diğer)", liste.len() - 8));
            }
        }
        cikti.push_str("\n\nUygulamak için: `/duzenle ");
        cikti.push_str(&klasor.display().to_string());
        cikti.push('`');
        return Ok(cikti);
    }

    let mut kayitlar: Vec<(String, String)> = Vec::with_capacity(plan.len());
    let mut kategori_sayac: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut hatalar: Vec<String> = Vec::new();

    for (eski, yeni, kat) in plan {
        if let Some(ebeveyn) = yeni.parent() {
            if let Err(e) = fs::create_dir_all(ebeveyn) {
                hatalar.push(format!("`{}` klasörü oluşturulamadı: {e}", ebeveyn.display()));
                continue;
            }
        }

        match fs::rename(&eski, &yeni) {
            Ok(()) => {
                kayitlar.push((
                    yeni.to_string_lossy().into_owned(),
                    eski.to_string_lossy().into_owned(),
                ));
                *kategori_sayac.entry(kat).or_insert(0) += 1;
            }
            Err(e) => {
                hatalar.push(format!("`{}` taşınamadı: {e}", eski.display()));
            }
        }
    }

    if !kayitlar.is_empty() {
        if let Some(ebeveyn) = gunluk.parent() {
            fs::create_dir_all(ebeveyn)
                .map_err(|e| format!("Günlük klasörü oluşturulamadı: {e}"))?;
        }
        let json = serde_json::to_string_pretty(&kayitlar)
            .map_err(|e| format!("Günlük serileştirilemedi: {e}"))?;
        fs::write(gunluk, json).map_err(|e| format!("Günlük yazılamadı: {e}"))?;
    }

    let mut cikti = format!(
        "**Düzenleme tamamlandı:** `{}` ({} dosya taşındı)\n",
        klasor.display(),
        kayitlar.len()
    );
    for (kat, adet) in kategori_sayac {
        cikti.push_str(&format!("- **{kat}**: {adet} dosya\n"));
    }
    if !hatalar.is_empty() {
        cikti.push_str(&format!("\nUyarılar ({}):\n", hatalar.len()));
        for h in hatalar.iter().take(5) {
            cikti.push_str(&format!("- {h}\n"));
        }
    }
    if !kayitlar.is_empty() {
        cikti.push_str("Geri almak için: `/duzenle geri-al`");
    }
    Ok(cikti.trim_end().to_string())
}

/// `%LOCALAPPDATA%\Ajan\son_duzenleme.json` günlüğündeki tüm dosyaları
/// tam olarak eski yollarına geri taşır ve günlüğü siler.
pub fn son_duzenlemeyi_geri_al() -> Result<String, String> {
    let gunluk = gunluk_yolu()?;
    geri_al_gunlukten(&gunluk)
}

fn geri_al_gunlukten(gunluk: &Path) -> Result<String, String> {
    if !gunluk.exists() {
        return Err("Geri alınacak düzenleme kaydı bulunamadı.".into());
    }

    let icerik = fs::read_to_string(gunluk)
        .map_err(|e| format!("Düzenleme günlüğü okunamadı: {e}"))?;
    let kayitlar: Vec<(String, String)> = serde_json::from_str(&icerik)
        .map_err(|e| format!("Düzenleme günlüğü bozuk: {e}"))?;

    if kayitlar.is_empty() {
        let _ = fs::remove_file(gunluk);
        return Ok("Geri alınacak dosya kaydı yoktu; boş günlük temizlendi.".into());
    }

    let mut geri_alinan = 0usize;
    let mut kalanlar: Vec<(String, String)> = Vec::new();
    let mut hatalar: Vec<String> = Vec::new();
    let mut kontrol_klasorleri: HashSet<PathBuf> = HashSet::new();

    for (yeni_str, eski_str) in kayitlar.into_iter().rev() {
        let yeni = PathBuf::from(&yeni_str);
        let eski = PathBuf::from(&eski_str);

        if !yeni.exists() {
            hatalar.push(format!("Taşınan dosya bulunamadı: `{yeni_str}`"));
            continue;
        }
        if eski.exists() {
            hatalar.push(format!("Eski konumda zaten dosya var, atlandı: `{eski_str}`"));
            kalanlar.push((yeni_str, eski_str));
            continue;
        }
        if let Some(ebeveyn) = eski.parent() {
            if let Err(e) = fs::create_dir_all(ebeveyn) {
                hatalar.push(format!("Eski klasör oluşturulamadı (`{}`): {e}", ebeveyn.display()));
                kalanlar.push((yeni_str, eski_str));
                continue;
            }
        }

        match fs::rename(&yeni, &eski) {
            Ok(()) => {
                geri_alinan += 1;
                if let Some(kat_klasor) = yeni.parent() {
                    kontrol_klasorleri.insert(kat_klasor.to_path_buf());
                }
            }
            Err(e) => {
                hatalar.push(format!("`{yeni_str}` geri taşınamadı: {e}"));
                kalanlar.push((yeni_str, eski_str));
            }
        }
    }

    // Boş kalan kategori klasörlerini temizle (içinde dosya varsa remove_dir zaten silmez).
    for k in kontrol_klasorleri {
        let _ = fs::remove_dir(k);
    }

    if kalanlar.is_empty() {
        fs::remove_file(gunluk)
            .map_err(|e| format!("Dosyalar geri alındı ama günlük silinemedi: {e}"))?;
    } else {
        kalanlar.reverse();
        if let Ok(json) = serde_json::to_string_pretty(&kalanlar) {
            let _ = fs::write(gunluk, json);
        }
    }

    let mut cikti = format!("**Geri alma tamamlandı:** {geri_alinan} dosya eski konumuna taşındı.");
    if !hatalar.is_empty() {
        cikti.push_str(&format!("\nUyarılar ({}):", hatalar.len()));
        for h in hatalar.iter().take(5) {
            cikti.push_str(&format!("\n- {h}"));
        }
    }
    Ok(cikti)
}

// ---------------------------------------------------------------------------
// Görsel dönüştürücü ve yeniden boyutlandırıcı (/gorsel)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GorselIslem {
    Png,
    Jpg,
    Kucult(u32),
}

/// `/gorsel` komut metnini işler.
pub fn gorsel_komut_isle(arg: &str) -> String {
    let mut trim = arg.trim();
    if let Some((ilk, kalan)) = trim.split_once(char::is_whitespace) {
        let ilk_low = ilk.to_lowercase();
        if ilk_low == "/gorsel" || ilk_low == "/görsel" {
            trim = kalan.trim();
        }
    } else {
        let low = trim.to_lowercase();
        if low == "/gorsel" || low == "/görsel" {
            trim = "";
        }
    }
    if trim.is_empty() {
        return GORSEL_KULLANIM.into();
    }
    let low = trim.to_lowercase();
    if low == "yardim" || low == "yardım" || low == "-h" || low == "--help" {
        return GORSEL_KULLANIM.into();
    }

    match gorsel_arguman_ayir(trim) {
        Ok((islem, dosya)) => match gorsel_isle(Path::new(&dosya), islem) {
            Ok(m) => m,
            Err(e) => format!("Görsel işleme hatası: {e}"),
        },
        Err(e) => format!("{e}\n{GORSEL_KULLANIM}"),
    }
}

fn gorsel_arguman_ayir(arg: &str) -> Result<(GorselIslem, String), String> {
    let (komut, kalan) = arg
        .trim()
        .split_once(char::is_whitespace)
        .ok_or_else(|| "Eksik parametre.".to_string())?;
    let kalan = kalan.trim();
    if kalan.is_empty() {
        return Err("Dosya yolu gerekli.".into());
    }

    match komut.to_lowercase().as_str() {
        "png" => Ok((GorselIslem::Png, tirnak_temizle(kalan).to_string())),
        "jpg" | "jpeg" => Ok((GorselIslem::Jpg, tirnak_temizle(kalan).to_string())),
        "kucult" | "küçült" => {
            let (dosya, genislik) = if let Some(ic) = kalan.strip_prefix('"') {
                let Some((yol, sonrasi)) = ic.split_once('"') else {
                    return Err("Kapanmamış tırnak işareti.".into());
                };
                let g = parse_opsiyonel_genislik(sonrasi.trim())?;
                (yol.to_string(), g)
            } else if let Some(ic) = kalan.strip_prefix('\'') {
                let Some((yol, sonrasi)) = ic.split_once('\'') else {
                    return Err("Kapanmamış tırnak işareti.".into());
                };
                let g = parse_opsiyonel_genislik(sonrasi.trim())?;
                (yol.to_string(), g)
            } else if let Some((onceki, son)) = kalan.rsplit_once(char::is_whitespace) {
                if let Ok(g) = son.trim().parse::<u32>() {
                    if g == 0 || g > MAKS_GENISLIK {
                        return Err(format!("Genişlik 1 ile {MAKS_GENISLIK} arasında olmalıdır."));
                    }
                    (onceki.trim().to_string(), g)
                } else {
                    (kalan.to_string(), VARSAYILAN_GENISLIK)
                }
            } else {
                (kalan.to_string(), VARSAYILAN_GENISLIK)
            };

            if dosya.is_empty() {
                return Err("Dosya yolu gerekli.".into());
            }
            Ok((GorselIslem::Kucult(genislik), dosya))
        }
        diger => Err(format!("Bilinmeyen görsel komutu: `{diger}`")),
    }
}

fn parse_opsiyonel_genislik(s: &str) -> Result<u32, String> {
    if s.is_empty() {
        return Ok(VARSAYILAN_GENISLIK);
    }
    let g = s
        .parse::<u32>()
        .map_err(|_| format!("Geçersiz genişlik değeri: `{s}`"))?;
    if g == 0 || g > MAKS_GENISLIK {
        return Err(format!("Genişlik 1 ile {MAKS_GENISLIK} arasında olmalıdır."));
    }
    Ok(g)
}

/// Orijinal dosyanın yanında, üzerine yazmadan yeni çıktı yolunu üretir.
fn gorsel_cikti_yolu(kaynak: &Path, islem: GorselIslem) -> Result<PathBuf, String> {
    let ebeveyn = kaynak.parent().unwrap_or_else(|| Path::new("."));
    let stem = kaynak
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or_else(|| "Geçersiz dosya adı.".to_string())?;
    let kaynak_ext = kaynak
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    let (onek, hedef_ext) = match islem {
        GorselIslem::Png => (format!("{stem}_png"), "png"),
        GorselIslem::Jpg => (format!("{stem}_jpg"), "jpg"),
        GorselIslem::Kucult(w) => {
            let ext = match kaynak_ext.as_str() {
                "jpg" | "jpeg" => "jpg",
                "bmp" => "bmp",
                "gif" => "gif",
                _ => "png",
            };
            (format!("{stem}_{w}px"), ext)
        }
    };

    let bos_kume = HashSet::new();
    let hedef_ad = format!("{onek}.{hedef_ext}");
    Ok(benzersiz_hedef_yol(ebeveyn, &hedef_ad, &bos_kume))
}

/// Windows `.NET System.Drawing` kullanarak görseli dönüştürür veya orantılı küçültür.
/// Orijinal dosyanın üzerine asla yazmaz.
pub fn gorsel_isle(kaynak: &Path, islem: GorselIslem) -> Result<String, String> {
    if !kaynak.exists() || !kaynak.is_file() {
        return Err(format!("Görsel dosyası bulunamadı: `{}`", kaynak.display()));
    }

    let hedef = gorsel_cikti_yolu(kaynak, islem)?;
    let (mod_str, genislik) = match islem {
        GorselIslem::Png => ("png", 0u32),
        GorselIslem::Jpg => ("jpg", 0u32),
        GorselIslem::Kucult(w) => ("kucult", w),
    };

    let ps_script = r#"
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
$src = $env:AJAN_SRC
$dst = $env:AJAN_DST
$mode = $env:AJAN_MODE
$targetW = [int]$env:AJAN_WIDTH

function Save-AsJpeg($bitmap, $path) {
    $enc = [System.Drawing.Imaging.ImageCodecInfo]::GetImageEncoders() | Where-Object { $_.MimeType -eq 'image/jpeg' } | Select-Object -First 1
    $ep = New-Object System.Drawing.Imaging.EncoderParameters(1)
    $ep.Param[0] = New-Object System.Drawing.Imaging.EncoderParameter([System.Drawing.Imaging.Encoder]::Quality, [long]90)
    $bitmap.Save($path, $enc, $ep)
}

$img = [System.Drawing.Image]::FromFile($src)
try {
    $origW = $img.Width
    $origH = $img.Height
    if ($mode -eq 'png') {
        $img.Save($dst, [System.Drawing.Imaging.ImageFormat]::Png)
        Write-Output "${origW}x${origH}->${origW}x${origH}"
    } elseif ($mode -eq 'jpg') {
        $bmp = New-Object System.Drawing.Bitmap($origW, $origH)
        try {
            $g = [System.Drawing.Graphics]::FromImage($bmp)
            try {
                $g.Clear([System.Drawing.Color]::White)
                $g.DrawImage($img, 0, 0, $origW, $origH)
            } finally { $g.Dispose() }
            Save-AsJpeg $bmp $dst
        } finally { $bmp.Dispose() }
        Write-Output "${origW}x${origH}->${origW}x${origH}"
    } elseif ($mode -eq 'kucult') {
        $newW = $targetW
        $newH = [Math]::Max(1, [int][Math]::Round($origH * ($newW / [double]$origW)))
        $bmp = New-Object System.Drawing.Bitmap($newW, $newH)
        try {
            $g = [System.Drawing.Graphics]::FromImage($bmp)
            try {
                $g.CompositingQuality = [System.Drawing.Drawing2D.CompositingQuality]::HighQuality
                $g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
                $g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::HighQuality
                $g.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
                $ext = [System.IO.Path]::GetExtension($dst).ToLowerInvariant()
                if ($ext -eq '.jpg' -or $ext -eq '.jpeg') {
                    $g.Clear([System.Drawing.Color]::White)
                }
                $g.DrawImage($img, 0, 0, $newW, $newH)
            } finally { $g.Dispose() }
            $ext = [System.IO.Path]::GetExtension($dst).ToLowerInvariant()
            if ($ext -eq '.jpg' -or $ext -eq '.jpeg') {
                Save-AsJpeg $bmp $dst
            } elseif ($ext -eq '.bmp') {
                $bmp.Save($dst, [System.Drawing.Imaging.ImageFormat]::Bmp)
            } elseif ($ext -eq '.gif') {
                $bmp.Save($dst, [System.Drawing.Imaging.ImageFormat]::Gif)
            } else {
                $bmp.Save($dst, [System.Drawing.Imaging.ImageFormat]::Png)
            }
        } finally { $bmp.Dispose() }
        Write-Output "${origW}x${origH}->${newW}x${newH}"
    } else {
        throw "Bilinmeyen mod: $mode"
    }
} finally {
    $img.Dispose()
}
"#;

    let mut cmd = Command::new("powershell");
    cmd.args([
        "-NoProfile",
        "-NonInteractive",
        "-ExecutionPolicy",
        "Bypass",
        "-Command",
        ps_script,
    ])
    .env("AJAN_SRC", kaynak)
    .env("AJAN_DST", &hedef)
    .env("AJAN_MODE", mod_str)
    .env("AJAN_WIDTH", genislik.to_string())
    .stdin(Stdio::null());

    #[cfg(windows)]
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let out = cmd
        .output()
        .map_err(|e| format!("PowerShell başlatılamadı: {e}"))?;

    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if err.is_empty() {
            "Görsel işleme başarısız oldu.".into()
        } else {
            err
        });
    }

    let boyut_bilgi = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let etiket = match islem {
        GorselIslem::Png => "PNG'ye dönüştürüldü",
        GorselIslem::Jpg => "JPG'ye dönüştürüldü",
        GorselIslem::Kucult(w) => return Ok(format!(
            "**Görsel küçültüldü ({w} px):** `{}` ({boyut_bilgi})",
            hedef.display()
        )),
    };
    Ok(format!(
        "**Görsel {etiket}:** `{}` ({boyut_bilgi})",
        hedef.display()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct GeciciKlasor(PathBuf);

    impl GeciciKlasor {
        fn yeni(onek: &str) -> Self {
            let ts = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            let dir = std::env::temp_dir().join(format!(
                "ajan_araclar_{onek}_{}_{}",
                std::process::id(),
                ts
            ));
            fs::create_dir_all(&dir).expect("geçici klasör oluşturulamadı");
            Self(dir)
        }

        fn yol(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for GeciciKlasor {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn uzanti_kategorileri_dogru() {
        assert_eq!(kategori_bul("jpg"), "Görseller");
        assert_eq!(kategori_bul(".PNG"), "Görseller");
        assert_eq!(kategori_bul("webp"), "Görseller");

        assert_eq!(kategori_bul("pdf"), "Belgeler");
        assert_eq!(kategori_bul("DOCX"), "Belgeler");
        assert_eq!(kategori_bul("md"), "Belgeler");

        assert_eq!(kategori_bul("zip"), "Arşivler");
        assert_eq!(kategori_bul("7z"), "Arşivler");

        assert_eq!(kategori_bul("rs"), "Kod");
        assert_eq!(kategori_bul("py"), "Kod");
        assert_eq!(kategori_bul("json"), "Kod");

        assert_eq!(kategori_bul("mp4"), "Video");
        assert_eq!(kategori_bul("MKV"), "Video");

        assert_eq!(kategori_bul("mp3"), "Ses");
        assert_eq!(kategori_bul("flac"), "Ses");

        assert_eq!(kategori_bul("xyz"), "Diğer");
        assert_eq!(kategori_bul(""), "Diğer");
    }

    #[test]
    fn onizle_dosyalari_tasimaz_ve_gizlileri_atlar() {
        let tmp = GeciciKlasor::yeni("onizle");
        let dir = tmp.yol();
        let gunluk = dir.join("_gunluk.json");

        fs::write(dir.join("resim.png"), b"img").unwrap();
        fs::write(dir.join("not.pdf"), b"pdf").unwrap();
        fs::write(dir.join(".gizli"), b"secret").unwrap();
        fs::create_dir_all(dir.join("AltKlasor")).unwrap();
        fs::write(dir.join("AltKlasor").join("iceride.txt"), b"sub").unwrap();

        let rapor = klasor_duzenle_gunlukle(dir, true, &gunluk).unwrap();
        assert!(rapor.contains("Önizleme"));
        assert!(rapor.contains("Görseller"));
        assert!(rapor.contains("Belgeler"));
        assert!(!rapor.contains(".gizli"));
        assert!(!rapor.contains("iceride.txt"));

        // Hiçbir dosya taşınmamış, klasör veya günlük oluşturulmamış olmalı.
        assert!(dir.join("resim.png").exists());
        assert!(dir.join("not.pdf").exists());
        assert!(dir.join(".gizli").exists());
        assert!(dir.join("AltKlasor").join("iceride.txt").exists());
        assert!(!dir.join("Görseller").exists());
        assert!(!dir.join("Belgeler").exists());
        assert!(!gunluk.exists());
    }

    #[test]
    fn duzenle_ve_geri_al_tam_dongu() {
        let tmp = GeciciKlasor::yeni("dongu");
        let dir = tmp.yol().join("hedef");
        let gunluk = tmp.yol().join("son_duzenleme.json");
        fs::create_dir_all(&dir).unwrap();

        // Çakışma senaryosu: Görseller/foto.JPG zaten mevcut.
        fs::create_dir_all(dir.join("Görseller")).unwrap();
        fs::write(dir.join("Görseller").join("foto.JPG"), b"mevcut-foto").unwrap();

        // Üst düzey dosyalar (tüm 7 kategori)
        fs::write(dir.join("foto.JPG"), b"yeni-foto").unwrap();
        fs::write(dir.join("rapor.pdf"), b"rapor-icerik").unwrap();
        fs::write(dir.join("yedek.zip"), b"zip-icerik").unwrap();
        fs::write(dir.join("main.rs"), b"fn main() {}").unwrap();
        fs::write(dir.join("klip.mp4"), b"video-icerik").unwrap();
        fs::write(dir.join("sarki.mp3"), b"ses-icerik").unwrap();
        fs::write(dir.join("bilinmeyen.xyz"), b"diger-icerik").unwrap();

        // Dokunulmaması gerekenler
        fs::write(dir.join(".gizli"), b"gizli").unwrap();
        fs::create_dir_all(dir.join("AltKlasor")).unwrap();
        fs::write(dir.join("AltKlasor").join("dokunma.txt"), b"alt").unwrap();

        // 1) Düzenle
        let ozet = klasor_duzenle_gunlukle(&dir, false, &gunluk).unwrap();
        assert!(ozet.contains("7 dosya taşındı"));
        assert!(gunluk.exists());

        // Çakışma önleme doğrulaması: eski Görseller/foto.JPG korunmalı, yeni dosya foto_1.JPG olmalı.
        assert_eq!(
            fs::read(dir.join("Görseller").join("foto.JPG")).unwrap(),
            b"mevcut-foto"
        );
        assert_eq!(
            fs::read(dir.join("Görseller").join("foto_1.JPG")).unwrap(),
            b"yeni-foto"
        );
        assert!(dir.join("Belgeler").join("rapor.pdf").exists());
        assert!(dir.join("Arşivler").join("yedek.zip").exists());
        assert!(dir.join("Kod").join("main.rs").exists());
        assert!(dir.join("Video").join("klip.mp4").exists());
        assert!(dir.join("Ses").join("sarki.mp3").exists());
        assert!(dir.join("Diğer").join("bilinmeyen.xyz").exists());

        // Alt klasör ve gizli dosya yerlerinde olmalı
        assert!(dir.join(".gizli").exists());
        assert!(dir.join("AltKlasor").join("dokunma.txt").exists());

        // Günlük JSON formatını doğrula: Vec<(String, String)>
        let kayitlar: Vec<(String, String)> =
            serde_json::from_str(&fs::read_to_string(&gunluk).unwrap()).unwrap();
        assert_eq!(kayitlar.len(), 7);

        // 2) Geri al
        let geri = geri_al_gunlukten(&gunluk).unwrap();
        assert!(geri.contains("7 dosya eski konumuna taşındı"));
        assert!(!gunluk.exists());

        // Tüm dosyalar tam eski yollarına ve içeriklerine dönmüş olmalı
        assert_eq!(fs::read(dir.join("foto.JPG")).unwrap(), b"yeni-foto");
        assert_eq!(fs::read(dir.join("rapor.pdf")).unwrap(), b"rapor-icerik");
        assert_eq!(fs::read(dir.join("yedek.zip")).unwrap(), b"zip-icerik");
        assert_eq!(fs::read(dir.join("main.rs")).unwrap(), b"fn main() {}");
        assert_eq!(fs::read(dir.join("klip.mp4")).unwrap(), b"video-icerik");
        assert_eq!(fs::read(dir.join("sarki.mp3")).unwrap(), b"ses-icerik");
        assert_eq!(fs::read(dir.join("bilinmeyen.xyz")).unwrap(), b"diger-icerik");

        // Önceden var olan Görseller/foto.JPG hâlâ bozulmadan durmalı
        assert_eq!(
            fs::read(dir.join("Görseller").join("foto.JPG")).unwrap(),
            b"mevcut-foto"
        );
        // Boş kalan yeni kategori klasörleri temizlenmiş olmalı
        assert!(!dir.join("Belgeler").exists());
        assert!(!dir.join("Arşivler").exists());
        assert!(!dir.join("Kod").exists());
        assert!(!dir.join("Video").exists());
        assert!(!dir.join("Ses").exists());
        assert!(!dir.join("Diğer").exists());
    }

    #[test]
    fn gorsel_cikti_yolu_cakisma_onler() {
        let tmp = GeciciKlasor::yeni("gorsel_yol");
        let kaynak = tmp.yol().join("manzara.png");
        fs::write(&kaynak, b"orig").unwrap();

        let p1 = gorsel_cikti_yolu(&kaynak, GorselIslem::Png).unwrap();
        assert_eq!(p1.file_name().unwrap(), "manzara_png.png");
        assert_ne!(p1, kaynak);

        fs::write(&p1, b"converted").unwrap();
        let p2 = gorsel_cikti_yolu(&kaynak, GorselIslem::Png).unwrap();
        assert_eq!(p2.file_name().unwrap(), "manzara_png_1.png");

        let k = gorsel_cikti_yolu(&kaynak, GorselIslem::Kucult(800)).unwrap();
        assert_eq!(k.file_name().unwrap(), "manzara_800px.png");
    }

    #[test]
    fn gorsel_arguman_ayirma() {
        assert_eq!(
            gorsel_arguman_ayir("png C:\\foto.jpg").unwrap(),
            (GorselIslem::Png, "C:\\foto.jpg".to_string())
        );
        assert_eq!(
            gorsel_arguman_ayir("jpg \"C:\\benim fotom.png\"").unwrap(),
            (GorselIslem::Jpg, "C:\\benim fotom.png".to_string())
        );
        assert_eq!(
            gorsel_arguman_ayir("kucult C:\\foto.png").unwrap(),
            (GorselIslem::Kucult(1280), "C:\\foto.png".to_string())
        );
        assert_eq!(
            gorsel_arguman_ayir("kucult \"C:\\benim fotom.png\" 640").unwrap(),
            (GorselIslem::Kucult(640), "C:\\benim fotom.png".to_string())
        );
        assert_eq!(
            gorsel_arguman_ayir("kucult C:\\benim fotom.png 900").unwrap(),
            (GorselIslem::Kucult(900), "C:\\benim fotom.png".to_string())
        );
    }
}
