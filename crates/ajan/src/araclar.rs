//! Yerel dosya ve görsel araçları (`/duzenle`, `/gorsel`).
//! Tamamen deterministiktir; model çağrısı yapmaz.
//!
//! - `/duzenle [onizle|geri-al] <klasor>`: Klasördeki üst düzey dosyaları uzantıya göre
//!   kategorize eder, isim çakışmalarını `_1`, `_2` ile önler ve geri alınabilir günlük
//!   (`%LOCALAPPDATA%\Ajan\son_duzenleme.json`) tutar.
//! - `/gorsel <png|jpg|kucult> <dosya> [genislik]`: Windows görsel bileşeni (WIC, `gorsel.rs`) ile
//!   dönüştürme veya orantılı yeniden boyutlandırma yapar.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

#[cfg(windows)]
use std::os::windows::fs::MetadataExt;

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

pub(crate) fn tirnak_temizle(s: &str) -> &str {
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

pub(crate) fn gizli_veya_sistem_mi(yol: &Path) -> bool {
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

/// Toplu işlerin dokunmadığı dosyalar: gizli/sistem, kısayol, inmekte olan, Ajan'ın ara dosyaları.
pub(crate) fn dokunulmaz(yol: &Path) -> bool {
    let u = yol.extension().and_then(|u| u.to_str()).unwrap_or("").to_ascii_lowercase();
    gizli_veya_sistem_mi(yol)
        || yol.file_name().is_some_and(|a| a.to_string_lossy().starts_with("~ajan-"))
        || matches!(u.as_str(), "lnk" | "url" | "crdownload" | "opdownload" | "part" | "partial" | "download" | "tmp")
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Yer {
    Var,
    /// Sürücüsü bağlı ve okunuyor, dosya orada değil.
    Yok,
    /// Sürücü ya da ağ bağlı değil, izin yok: silinip silinmediği bilinemez.
    Erisilemez,
}

pub(crate) fn yer_durumu(yol: &Path) -> Yer {
    let yok = |e: &std::io::Error| e.kind() == std::io::ErrorKind::NotFound;
    match fs::symlink_metadata(yol) {
        Ok(_) => return Yer::Var,
        Err(e) if !yok(&e) => return Yer::Erisilemez,
        Err(_) => {}
    }
    // Bağlı olmayan sürücü de "bulunamadı" der; var olan ilk üst klasör aranır.
    for ust in yol.ancestors().skip(1) {
        match fs::read_dir(ust) {
            Ok(_) => return Yer::Yok,
            Err(e) if !yok(&e) => return Yer::Erisilemez,
            Err(_) => {}
        }
    }
    Yer::Erisilemez
}

pub(crate) fn kucuk_yol(p: &Path) -> PathBuf {
    PathBuf::from(p.to_string_lossy().to_lowercase())
}

/// `fs::rename` var olan dosyayı ezer; burada hedef doluysa dosya yerinde kalır.
fn ezmeden_tasi(eski: &Path, yeni: &Path) -> std::io::Result<()> {
    if fs::symlink_metadata(yeni).is_ok() {
        return Err(std::io::ErrorKind::AlreadyExists.into());
    }
    adini_degistir(eski, yeni)
}

/// Denetimle tasima arasinda beliren dosyayi da ezmez.
#[cfg(windows)]
fn adini_degistir(eski: &Path, yeni: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::{MoveFileExW, MOVE_FILE_FLAGS};
    // Uzun yol oneki yalniz tam yolda gecerlidir.
    let genis = |p: &Path| -> std::io::Result<Vec<u16>> {
        let p = std::path::absolute(p)?;
        let v: Vec<u16> = p.as_os_str().encode_wide().collect();
        let on = if v.len() < 248 || v.starts_with(&[92, 92]) { "" } else { r"\\?\" };
        Ok(on.encode_utf16().chain(v).chain([0]).collect())
    };
    let (a, b) = (genis(eski)?, genis(yeni)?);
    unsafe { MoveFileExW(PCWSTR(a.as_ptr()), PCWSTR(b.as_ptr()), MOVE_FILE_FLAGS(0)) }
        .map_err(|_| std::io::Error::last_os_error())
}

#[cfg(not(windows))]
fn adini_degistir(eski: &Path, yeni: &Path) -> std::io::Result<()> {
    fs::rename(eski, yeni)
}

/// Kırık sembolik bağlantı da yeri doldurur; `exists` onu boş sanır.
fn bos_mu(p: &Path) -> bool {
    fs::symlink_metadata(p).is_err()
}

/// Hedef klasörde isim çakışması varsa `_1`, `_2`, ... ekleyerek güvenli hedef yol üretir.
pub(crate) fn benzersiz_hedef_yol(hedef_klasor: &Path, dosya_adi: &str, ayrilanlar: &HashSet<PathBuf>) -> PathBuf {
    let ilk = hedef_klasor.join(dosya_adi);
    // Windows'ta `A.txt` ile `a.txt` ayni dosyadir.
    let ayrildi = |p: &Path| ayrilanlar.contains(&kucuk_yol(p));
    if bos_mu(&ilk) && !ayrildi(&ilk) {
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
        if bos_mu(&aday) && !ayrildi(&aday) {
            return aday;
        }
        i += 1;
    }
}

/// "indirilenler", "masaüstü" gibi bir ad ya da tam yol -> klasör.
pub fn klasor_coz(ad: &str) -> Result<PathBuf, String> {
    let ad = tirnak_temizle(ad);
    let yol = PathBuf::from(ad);
    if yol.is_absolute() {
        return if yol.is_dir() { Ok(yol) } else { Err(format!("Klasör bulunamadı: `{ad}`")) };
    }
    bilinen_klasor(&guvenlik::fold(ad)).ok_or_else(|| {
        format!("`{ad}` klasörünü tanımıyorum. İndirilenler, masaüstü, belgeler, resimler ya da klasörün tam yolunu söyle.")
    })
}

#[cfg(windows)]
pub(crate) fn bilinen_klasor(ad: &str) -> Option<PathBuf> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{
        FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Music, FOLDERID_Pictures, FOLDERID_Videos,
        SHGetKnownFolderPath, KF_FLAG_DEFAULT,
    };
    let id = match ad {
        "indirilenler" | "downloads" => FOLDERID_Downloads,
        "masaustu" | "desktop" => FOLDERID_Desktop,
        "belgeler" | "belgelerim" | "documents" => FOLDERID_Documents,
        "resimler" | "resimlerim" | "pictures" => FOLDERID_Pictures,
        "videolar" | "videolarim" | "videos" => FOLDERID_Videos,
        "muzikler" | "muziklerim" | "muzik" | "music" => FOLDERID_Music,
        _ => return None,
    };
    unsafe {
        let p = SHGetKnownFolderPath(&id, KF_FLAG_DEFAULT, None).ok()?;
        let s = p.to_string();
        CoTaskMemFree(Some(p.0 as *const _));
        s.ok().map(PathBuf::from).filter(|p| p.is_dir())
    }
}

#[cfg(not(windows))]
pub(crate) fn bilinen_klasor(ad: &str) -> Option<PathBuf> {
    let alt = match ad {
        "indirilenler" | "downloads" => "Downloads",
        "masaustu" | "desktop" => "Desktop",
        "belgeler" | "belgelerim" | "documents" => "Documents",
        "resimler" | "resimlerim" | "pictures" => "Pictures",
        "videolar" | "videolarim" | "videos" => "Movies",
        "muzikler" | "muziklerim" | "muzik" | "music" => "Music",
        _ => return None,
    };
    Some(PathBuf::from(std::env::var_os("HOME")?).join(alt)).filter(|p| p.is_dir())
}

/// Planı gösterip onay aldıktan sonra tam o planı uygular; arada gelen dosyaya dokunulmaz.
pub fn sorarak_duzenle(ad: &str, onayla: &dyn Fn(&str) -> bool) -> String {
    let is = || sorarak_duzenle_gunlukle(&klasor_coz(ad)?, onayla, &gunluk_yolu()?);
    is().unwrap_or_else(|e| format!("Düzenleme hatası: {e}"))
}

fn sorarak_duzenle_gunlukle(klasor: &Path, onayla: &dyn Fn(&str) -> bool, gunluk: &Path) -> Result<String, String> {
    let plan = duzen_plani(klasor)?;
    // Taşınacak dosya yoksa sorulacak bir şey de yok.
    if plan.is_empty() {
        return Ok(duzenlenecek_yok(klasor));
    }
    let soru = format!("Dosyalar türüne göre alt klasörlere taşınacak: {}", plan_yaz(klasor, &plan));
    if !onayla(&soru.replace("**", "")) {
        return Ok("Tamam, hiçbir dosyayı taşımadım.".into());
    }
    plani_uygula(klasor, plan, gunluk, &mut ezmeden_tasi).map(|m| format!("{m}\n\nGeri almak için \"son düzenlemeyi geri al\" yaz."))
}

/// Yolsuz verilen görsel adını masaüstü, indirilenler, belgeler ve resimlerde arar.
pub fn gorsel_bul(ad: &str) -> Result<PathBuf, String> {
    let ad = tirnak_temizle(ad);
    let yol = PathBuf::from(ad);
    if yol.is_absolute() || yol.is_file() {
        return Ok(yol);
    }
    let kokler: Vec<PathBuf> =
        ["masaustu", "indirilenler", "belgeler", "resimler"].iter().filter_map(|k| bilinen_klasor(k)).collect();
    gorsel_ara(&kokler, ad)
}

fn gorsel_ara(kokler: &[PathBuf], ad: &str) -> Result<PathBuf, String> {
    let aranan = guvenlik::fold(ad);
    let (mut sira, mut bulunan): (Vec<(PathBuf, u8)>, Vec<PathBuf>) = (kokler.iter().map(|k| (k.clone(), 0)).collect(), vec![]);
    let mut bakilan = 0;
    'ara: while let Some((k, derinlik)) = sira.pop() {
        for g in fs::read_dir(&k).into_iter().flatten().flatten() {
            bakilan += 1;
            if bakilan > 50_000 {
                break 'ara;
            }
            let Ok(t) = g.file_type() else { continue };
            if t.is_dir() && derinlik < 3 {
                sira.push((g.path(), derinlik + 1));
            } else if t.is_file() && guvenlik::fold(&g.file_name().to_string_lossy()) == aranan && !bulunan.contains(&g.path()) {
                bulunan.push(g.path());
            }
        }
    }
    match &bulunan[..] {
        [] => Err(format!("`{ad}` adlı görseli masaüstü, indirilenler, belgeler ve resimlerde bulamadım; tam yolunu yaz.")),
        [bir] => Ok(bir.clone()),
        cok => Err(format!(
            "`{ad}` adında {} dosya var; hangisi olduğunu tam yoluyla yaz:\n{}",
            cok.len(),
            cok.iter().take(5).map(|p| format!("- `{}`", p.display())).collect::<Vec<_>>().join("\n")
        )),
    }
}

/// `/duzenle` komut metnini işler.
pub fn duzenle_komut_isle(arg: &str) -> String {
    let mut trim = arg.trim();
    if let Some((ilk, kalan)) = trim.split_once(char::is_whitespace) {
        if guvenlik::fold(ilk) == "/duzenle" {
            trim = kalan.trim();
        }
    } else if guvenlik::fold(trim) == "/duzenle" {
        trim = "";
    }
    if trim.is_empty() {
        return DUZENLE_KULLANIM.into();
    }
    // `to_lowercase` "İ"yi iki karaktere boler.
    let low = guvenlik::fold(trim);
    if matches!(low.as_str(), "yardim" | "-h" | "--help") {
        return DUZENLE_KULLANIM.into();
    }
    if low == "geri-al" || low == "gerial" || low == "geri al" {
        return match son_duzenlemeyi_geri_al() {
            Ok(m) => m,
            Err(e) => format!("Geri alma hatası: {e}"),
        };
    }

    let (onizle, ham_yol) = if let Some((ilk, kalan)) = trim.split_once(char::is_whitespace) {
        if guvenlik::fold(ilk) == "onizle" {
            (true, kalan)
        } else {
            (false, trim)
        }
    } else if low == "onizle" {
        return "Önizleme için klasör yolu gerekli. Örnek: `/duzenle onizle C:\\Users\\Kullanici\\Downloads`".into();
    } else {
        (false, trim)
    };

    let yol_str = tirnak_temizle(ham_yol);
    if yol_str.is_empty() {
        return DUZENLE_KULLANIM.into();
    }

    let yol = Path::new(yol_str);
    let klasor = if yol.is_dir() { None } else { bilinen_klasor(&guvenlik::fold(yol_str)) }.unwrap_or_else(|| yol.to_path_buf());
    match klasor_duzenle(&klasor, onizle) {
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
    klasor_duzenle_tasiyarak(klasor, onizle, gunluk, &mut ezmeden_tasi)
}

fn degisim_ani(yol: &Path) -> Option<std::time::SystemTime> {
    fs::metadata(yol).ok()?.modified().ok()
}

/// Günlüğün tarihi işin zamanıdır (`son_duzenleme_zamani`); yeniden yazmak onu tazelemesin.
fn tarihiyle_yaz(gunluk: &Path, b: impl AsRef<[u8]>, an: Option<std::time::SystemTime>) -> std::io::Result<()> {
    crate::dosya::atomik_yaz(gunluk, b)?;
    match an {
        Some(an) => fs::OpenOptions::new().write(true).open(gunluk)?.set_modified(an),
        None => Ok(()),
    }
}

fn gunluk_yaz(gunluk: &Path, kayitlar: &[(String, String)]) -> Result<(), String> {
    let json = serde_json::to_string_pretty(kayitlar).map_err(|e| format!("Günlük serileştirilemedi: {e}"))?;
    crate::dosya::atomik_yaz(gunluk, json).map_err(|e| format!("Günlük yazılamadı: {e}"))
}

type Plan = Vec<(PathBuf, PathBuf, &'static str)>;

fn klasor_duzenle_tasiyarak(
    klasor: &Path,
    onizle: bool,
    gunluk: &Path,
    tasi: &mut dyn FnMut(&Path, &Path) -> std::io::Result<()>,
) -> Result<String, String> {
    let plan = duzen_plani(klasor)?;
    if plan.is_empty() {
        return Ok(duzenlenecek_yok(klasor));
    }
    if onizle {
        let baslik = format!("**Önizleme (hiçbir dosya taşınmadı):** {}", plan_yaz(klasor, &plan));
        return Ok(format!("{baslik}\n\nUygulamak için: `/duzenle {}`", klasor.display()));
    }
    plani_uygula(klasor, plan, gunluk, tasi)
}

fn duzenlenecek_yok(klasor: &Path) -> String {
    format!("Düzenlenecek üst düzey dosya bulunamadı: `{}`", klasor.display())
}

fn duzen_plani(klasor: &Path) -> Result<Plan, String> {
    // Günlük başka klasörden de geri alınır.
    let klasor = &std::path::absolute(klasor).map_err(|e| format!("Klasör yolu çözülemedi: {e}"))?;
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
        if dokunulmaz(&yol) {
            continue;
        }
        dosyalar.push(yol);
    }

    dosyalar.sort();

    let mut plan: Plan = Vec::with_capacity(dosyalar.len());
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
        ayrilanlar.insert(kucuk_yol(&yeni));
        plan.push((eski, yeni, kategori));
    }

    Ok(plan)
}

/// "`klasör` (n dosya)" ve kategorilere göre adlar.
fn plan_yaz(klasor: &Path, plan: &Plan) -> String {
    let mut gruplar: BTreeMap<&'static str, Vec<String>> = BTreeMap::new();
    for (eski, yeni, kat) in plan {
        let eski_ad = eski.file_name().and_then(|n| n.to_str()).unwrap_or("?");
        let yeni_ad = yeni.file_name().and_then(|n| n.to_str()).unwrap_or("?");
        let satir = if eski_ad == yeni_ad { eski_ad.to_string() } else { format!("{eski_ad} -> {yeni_ad}") };
        gruplar.entry(*kat).or_default().push(satir);
    }
    let mut cikti = format!("`{}` ({} dosya)\n", klasor.display(), plan.len());
    for (kat, liste) in gruplar {
        cikti.push_str(&format!("\n- **{kat}** ({}): ", liste.len()));
        let gosterilen: Vec<&str> = liste.iter().take(8).map(String::as_str).collect();
        cikti.push_str(&gosterilen.join(", "));
        if liste.len() > 8 {
            cikti.push_str(&format!(" (+{} diğer)", liste.len() - 8));
        }
    }
    cikti
}

fn plani_uygula(
    klasor: &Path,
    plan: Plan,
    gunluk: &Path,
    tasi: &mut dyn FnMut(&Path, &Path) -> std::io::Result<()>,
) -> Result<String, String> {
    let _k = crate::dosya::kilitle(gunluk);
    // Plan taşımadan önce günlüğe girer: iş ortada kesilirse taşınanlar yine geri alınabilir.
    let onceki_gunluk = match fs::read(gunluk) {
        Ok(b) => Some((b, degisim_ani(gunluk))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("Günlük okunamadı, hiçbir dosya taşınmadı: {e}")),
    };
    let cift = |eski: &Path, yeni: &Path| (yeni.to_string_lossy().into_owned(), eski.to_string_lossy().into_owned());
    let planlanan: Vec<_> = plan.iter().map(|(eski, yeni, _)| cift(eski, yeni)).collect();
    gunluk_yaz(gunluk, &planlanan).map_err(|e| format!("{e} (hiçbir dosya taşınmadı)"))?;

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

        match tasi(&eski, &yeni) {
            Ok(()) => {
                kayitlar.push(cift(&eski, &yeni));
                *kategori_sayac.entry(kat).or_insert(0) += 1;
            }
            Err(e) => {
                hatalar.push(format!("`{}` taşınamadı: {e}", eski.display()));
            }
        }
    }

    if kayitlar.is_empty() {
        // Hiçbir şey taşınmadı: önceki düzenleme geri alınabilir kalır.
        let _ = match onceki_gunluk {
            Some((b, an)) => tarihiyle_yaz(gunluk, b, an),
            None => fs::remove_file(gunluk),
        };
    } else if !hatalar.is_empty() {
        // Yazılamazsa plan yerinde kalır; geri alma taşınmamış dosyaları atlar.
        let _ = gunluk_yaz(gunluk, &kayitlar);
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

/// Geri alınabilir son klasör düzenlemesinin zamanı.
pub fn son_duzenleme_zamani() -> Option<std::time::SystemTime> {
    degisim_ani(&gunluk_yolu().ok()?)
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
    let _k = crate::dosya::kilitle(gunluk);

    let is_ani = degisim_ani(gunluk);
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

        if [&yeni, &eski].iter().any(|p| yer_durumu(p) == Yer::Erisilemez) {
            hatalar.push(format!("Şu an erişilemiyor, kaydı duruyor: `{yeni_str}`"));
            kalanlar.push((yeni_str, eski_str));
            continue;
        }
        if !yeni.exists() {
            // Düzenleme ortada kesilmiş ve sıra bu dosyaya gelmemiş.
            if eski.exists() {
                continue;
            }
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

        match ezmeden_tasi(&yeni, &eski) {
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
            let _ = tarihiyle_yaz(gunluk, json, is_ani);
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
        if guvenlik::fold(ilk) == "/gorsel" {
            trim = kalan.trim();
        }
    } else if guvenlik::fold(trim) == "/gorsel" {
        trim = "";
    }
    if trim.is_empty() {
        return GORSEL_KULLANIM.into();
    }
    if matches!(guvenlik::fold(trim).as_str(), "yardim" | "-h" | "--help") {
        return GORSEL_KULLANIM.into();
    }

    match gorsel_arguman_ayir(trim) {
        Ok((islem, dosya)) => match gorsel_bul(&dosya).and_then(|d| gorsel_isle(&d, islem)) {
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

    match guvenlik::fold(komut).as_str() {
        "png" => Ok((GorselIslem::Png, tirnak_temizle(kalan).to_string())),
        "jpg" | "jpeg" => Ok((GorselIslem::Jpg, tirnak_temizle(kalan).to_string())),
        "kucult" => {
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

/// Baytları yalnızca yeni bir dosyaya yazar; yazma yarıda kalırsa dosyayı siler.
#[cfg(windows)]
fn yeni_dosyaya_yaz(hedef: &Path, bayt: &[u8]) -> std::io::Result<()> {
    let mut dosya = fs::OpenOptions::new().write(true).create_new(true).open(hedef)?;
    let sonuc = std::io::Write::write_all(&mut dosya, bayt);
    drop(dosya);
    if sonuc.is_err() {
        let _ = fs::remove_file(hedef);
    }
    sonuc
}

/// Görseli WIC ile dönüştürür veya orantılı küçültür.
/// Orijinal dosyanın üzerine asla yazmaz.
#[cfg(windows)]
pub fn gorsel_isle(kaynak: &Path, islem: GorselIslem) -> Result<String, String> {
    if !kaynak.exists() || !kaynak.is_file() {
        return Err(format!("Görsel dosyası bulunamadı: `{}`", kaynak.display()));
    }

    let mut hedef = gorsel_cikti_yolu(kaynak, islem)?;
    let uzanti = hedef.extension().and_then(|e| e.to_str()).unwrap_or("png").to_string();
    let genislik = match islem {
        GorselIslem::Kucult(w) => Some(w),
        _ => None,
    };
    let s = crate::gorsel::donustur(kaynak, &uzanti, genislik)?;
    if s.bayt.is_empty() {
        return Ok(format!("Görsel zaten küçük ({} piksel genişlikte); yeni dosya oluşturmadım.", s.eski.0));
    }
    loop {
        match yeni_dosyaya_yaz(&hedef, &s.bayt) {
            Ok(()) => break,
            // Ad bu arada başkası tarafından alındı: sıradaki boş ad denenir.
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                let sonraki = gorsel_cikti_yolu(kaynak, islem)?;
                if sonraki == hedef {
                    return Err(format!("Çıktı dosyası yazılamadı: {e}"));
                }
                hedef = sonraki;
            }
            Err(e) => return Err(format!("Çıktı dosyası yazılamadı: {e}")),
        }
    }

    let boyut_bilgi = format!("{}x{}->{}x{}", s.eski.0, s.eski.1, s.yeni.0, s.yeni.1);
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

/// Görsel dönüştürme yalnızca Windows bileşenleriyle yapılır.
#[cfg(not(windows))]
pub fn gorsel_isle(kaynak: &Path, islem: GorselIslem) -> Result<String, String> {
    if !kaynak.is_file() {
        return Err(format!("Görsel dosyası bulunamadı: `{}`", kaynak.display()));
    }
    gorsel_cikti_yolu(kaynak, islem)?;
    Err("Görsel dönüştürme bu platformda desteklenmiyor.".into())
}

/// Bağlı olmayan bir sürücünün kökü.
#[cfg(all(test, windows))]
pub(crate) fn bos_surucu() -> PathBuf {
    (b'A'..=b'Z').rev().map(|h| PathBuf::from(format!(r"{}:\", h as char))).find(|p| fs::metadata(p).is_err()).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn harf_farkli_adlar_birbirini_ezmez() {
        let dir = std::env::temp_dir().join(format!("ajan-harf-{}", std::process::id()));
        fs::create_dir_all(dir.join("Belgeler")).unwrap();
        fs::write(dir.join("Belgeler").join("a.txt"), "eski").unwrap();
        fs::write(dir.join("A_1.txt"), "bir").unwrap();
        fs::write(dir.join("a.txt"), "iki").unwrap();
        klasor_duzenle_gunlukle(&dir, false, &dir.join("gunluk.json")).unwrap();
        let mut v: Vec<String> =
            fs::read_dir(dir.join("Belgeler")).unwrap().map(|e| fs::read_to_string(e.unwrap().path()).unwrap()).collect();
        v.sort();
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(v, ["bir", "eski", "iki"]);
    }

    #[test]
    fn klasor_ve_gorsel_adindan_bulunur() {
        assert!(klasor_coz("uydurma klasör").is_err() && klasor_coz(r"C:\yok\boyle").is_err());
        #[cfg(windows)]
        assert!(klasor_coz("İndirilenler").unwrap().is_absolute());
        let g = GeciciKlasor::yeni("gorsel_ara");
        fs::create_dir_all(g.yol().join("a")).unwrap();
        fs::write(g.yol().join("a").join("Tatil Şöyle.PNG"), "x").unwrap();
        let k = [g.yol().to_path_buf()];
        assert!(gorsel_ara(&k, "tatil şöyle.png").unwrap().ends_with("Tatil Şöyle.PNG"));
        assert!(gorsel_ara(&k, "yok.png").is_err());
        fs::write(g.yol().join("tatil şöyle.png"), "y").unwrap();
        assert!(gorsel_ara(&k, "tatil şöyle.png").unwrap_err().contains("2 dosya"));
    }

    #[test]
    fn onaysiz_duzenleme_dosya_tasimaz() {
        let g = GeciciKlasor::yeni("sorarak");
        assert!(sorarak_duzenle(&g.yol().display().to_string(), &|_| panic!("bos klasorde sorulmaz")).contains("bulunamadı"));
        fs::write(g.yol().join("a.txt"), "x").unwrap();
        let soruldu = std::cell::Cell::new(false);
        let m = sorarak_duzenle(&g.yol().display().to_string(), &|p| {
            soruldu.set(p.contains("a.txt") && !p.contains("/duzenle"));
            false
        });
        assert!(soruldu.get() && m.contains("taşımadım") && g.yol().join("a.txt").is_file());
    }

    #[test]
    fn onaydan_sonra_gelen_dosya_tasinmaz() {
        let g = GeciciKlasor::yeni("sonradan");
        let d = g.yol().join("k");
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("a.txt"), "x").unwrap();
        let m = sorarak_duzenle_gunlukle(&d, &|_| {
            fs::write(d.join("b.txt"), "y").unwrap();
            true
        }, &g.yol().join("g.json")).unwrap();
        assert!(m.contains("(1 dosya taşındı)"), "{m}");
        assert!(d.join("b.txt").is_file() && d.join("Belgeler").join("a.txt").is_file());
    }

    #[test]
    fn kisayol_ve_inen_dosya_duzenlenmez() {
        let g = GeciciKlasor::yeni("kisayol");
        for ad in ["a.txt", "k.lnk", "s.URL", "f.zip.crdownload", "v.part", "x.opdownload", "~ajan-1-0.tmp"] {
            fs::write(g.yol().join(ad), "x").unwrap();
        }
        let p = duzen_plani(g.yol()).unwrap();
        assert!(p.len() == 1 && p[0].0.ends_with("a.txt"), "{p:?}");
    }

    #[test]
    fn yeniden_yazilan_gunluk_isin_tarihini_korur() {
        let g = GeciciKlasor::yeni("tarih");
        let (d, gunluk) = (g.yol().join("k"), g.yol().join("g.json"));
        fs::create_dir_all(&d).unwrap();
        for ad in ["a.txt", "b.txt"] {
            fs::write(d.join(ad), ad).unwrap();
        }
        klasor_duzenle_gunlukle(&d, false, &gunluk).unwrap();
        let eski = UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
        fs::OpenOptions::new().write(true).open(&gunluk).unwrap().set_modified(eski).unwrap();
        // Hiçbir şey taşınamayan yeni düzenleme.
        fs::write(d.join("c.txt"), "c").unwrap();
        klasor_duzenle_tasiyarak(&d, false, &gunluk, &mut |_, _| Err(std::io::ErrorKind::PermissionDenied.into())).unwrap();
        assert_eq!(degisim_ani(&gunluk), Some(eski));
        // Yarım geri alma.
        fs::write(d.join("a.txt"), "yabancı").unwrap();
        assert!(geri_al_gunlukten(&gunluk).unwrap().contains("1 dosya"));
        assert_eq!(degisim_ani(&gunluk), Some(eski));
        // Yeni iş ise yeni tarih alır.
        klasor_duzenle_gunlukle(&d, false, &gunluk).unwrap();
        assert!(degisim_ani(&gunluk) > Some(eski));
    }

    #[test]
    #[cfg(windows)]
    fn bagli_olmayan_surucu_geri_alma_kaydini_silmez() {
        let g = GeciciKlasor::yeni("surucu");
        let (gunluk, yok) = (g.yol().join("g.json"), bos_surucu());
        let yaz = |p: &Path| (p.join("Belgeler").join("a.txt").display().to_string(), p.join("a.txt").display().to_string());
        let k = vec![yaz(&yok), yaz(g.yol())];
        gunluk_yaz(&gunluk, &k).unwrap();
        for _ in 0..3 {
            assert!(geri_al_gunlukten(&gunluk).unwrap().contains("erişilemiyor"));
            let kalan: Vec<(String, String)> = serde_json::from_slice(&fs::read(&gunluk).unwrap()).unwrap();
            // Bağlı sürücüde gerçekten olmayan dosyanın kaydı ise çıkar.
            assert_eq!(kalan, k[..1]);
        }
        assert_eq!(yer_durumu(&g.yol().join("x").join("y")), Yer::Yok);
        assert_eq!(yer_durumu(g.yol()), Yer::Var);
    }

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
    fn var_olan_dosya_ezilmez_ve_bagil_klasor_tam_yola_cevrilir() {
        let d = std::env::temp_dir().join(format!("ajan-arac-tasi-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        let (a, b) = (d.join("a.txt"), d.join("ö b.txt"));
        fs::write(&a, "a").unwrap();
        fs::write(&b, "b").unwrap();
        // Denetim gectikten sonra beliren dosya.
        assert!(adini_degistir(&a, &b).is_err() || cfg!(not(windows)));
        assert!(cfg!(not(windows)) || fs::read_to_string(&b).unwrap() == "b" && a.exists());
        // Windows disinda ad degistirme hedefi ezer: kaynak yeniden yazilir.
        fs::write(&a, "a").unwrap();
        fs::remove_file(&b).unwrap();
        ezmeden_tasi(&a, &b).unwrap();
        assert!(b.exists() && !a.exists());
        let _ = fs::remove_dir_all(&d);
        // Testin calisma klasoru paketin kendisidir; yalniz plan cikar.
        assert!(duzen_plani(Path::new(".")).unwrap().iter().all(|(e, y, _)| e.is_absolute() && y.is_absolute()));
    }

    #[test]
    fn buyuk_turkce_harfli_alt_komut_taninir() {
        assert!(duzenle_komut_isle("ÖNİZLE").starts_with("Önizleme için"));
        assert!(duzenle_komut_isle("/DÜZENLE").contains(DUZENLE_KULLANIM));
        assert_eq!(gorsel_arguman_ayir("KÜÇÜLT a.png 200").unwrap(), (GorselIslem::Kucult(200), "a.png".into()));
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
    fn ortada_kesilen_duzenleme_geri_alinabilir() {
        let tmp = GeciciKlasor::yeni("kesik");
        let dir = tmp.yol().join("hedef");
        let gunluk = tmp.yol().join("son_duzenleme.json");
        fs::create_dir_all(&dir).unwrap();
        for ad in ["a.pdf", "b.png", "c.zip"] {
            fs::write(dir.join(ad), ad).unwrap();
        }
        // Süreç üçüncü dosyada ölür.
        let mut sayac = 0;
        let kesildi = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            klasor_duzenle_tasiyarak(&dir, false, &gunluk, &mut |eski, yeni| {
                sayac += 1;
                assert!(sayac < 3, "süreç kesildi");
                fs::rename(eski, yeni)
            })
        }));
        assert!(kesildi.is_err());
        assert!(!dir.join("a.pdf").exists() && !dir.join("b.png").exists() && dir.join("c.zip").exists());

        let geri = geri_al_gunlukten(&gunluk).unwrap();
        assert!(geri.contains("2 dosya") && !geri.contains("Uyarılar"), "{geri}");
        for ad in ["a.pdf", "b.png", "c.zip"] {
            assert_eq!(fs::read(dir.join(ad)).unwrap(), ad.as_bytes());
        }
        assert!(!gunluk.exists());
    }

    #[test]
    fn tasinamayan_dosyalar_onceki_gunlugu_bozmaz() {
        let tmp = GeciciKlasor::yeni("gunluk");
        let dir = tmp.yol().join("hedef");
        let gunluk = tmp.yol().join("son_duzenleme.json");
        fs::create_dir_all(&dir).unwrap();
        for ad in ["a.pdf", "b.png"] {
            fs::write(dir.join(ad), ad).unwrap();
        }
        let hata = || std::io::Error::from(std::io::ErrorKind::PermissionDenied);
        // Hiçbiri taşınamadı: günlük eski haline döner.
        klasor_duzenle_tasiyarak(&dir, false, &gunluk, &mut |_, _| Err(hata())).unwrap();
        assert!(!gunluk.exists());
        fs::write(&gunluk, "[]").unwrap();
        klasor_duzenle_tasiyarak(&dir, false, &gunluk, &mut |_, _| Err(hata())).unwrap();
        assert_eq!(fs::read(&gunluk).unwrap(), b"[]");
        // Biri taşındı: günlükte yalnız o kalır.
        klasor_duzenle_tasiyarak(&dir, false, &gunluk, &mut |e, y| {
            if e.ends_with("a.pdf") { Err(hata()) } else { fs::rename(e, y) }
        })
        .unwrap();
        let k: Vec<(String, String)> = serde_json::from_slice(&fs::read(&gunluk).unwrap()).unwrap();
        assert!(k.len() == 1 && k[0].1.ends_with("b.png"), "{k:?}");

        // Günlük yazılamıyorsa hiçbir dosya yerinden oynamaz.
        let engel = tmp.yol().join("engel");
        fs::write(&engel, b"").unwrap();
        assert!(klasor_duzenle_gunlukle(&dir, false, &engel.join("g.json")).unwrap_err().contains("taşınmadı"));
        assert!(dir.join("a.pdf").exists());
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

    /// Sol yarısı opak kırmızı, sağ yarısı tam saydam 32 bit BMP'yi PNG'ye çevirip kaynak üretir.
    #[cfg(windows)]
    fn saydam_png(dir: &Path, en: u32, boy: u32) -> PathBuf {
        let mut b = b"BM".to_vec();
        for v in [122 + en * boy * 4, 0, 122, 108, en, boy, 1 | 32 << 16, 3, en * boy * 4, 3780, 3780, 0, 0] {
            b.extend(v.to_le_bytes());
        }
        for v in [0x00ff_0000u32, 0xff00, 0xff, 0xff00_0000, 0x7352_4742] {
            b.extend(v.to_le_bytes());
        }
        b.resize(122, 0);
        for _ in 0..boy {
            for x in 0..en {
                b.extend(if x < en / 2 { [0, 0, 255, 255] } else { [0, 0, 0, 0] });
            }
        }
        let bmp = dir.join("kaynak.bmp");
        fs::write(&bmp, b).unwrap();
        gorsel_isle(&bmp, GorselIslem::Png).unwrap();
        let png = dir.join("saydam görsel.png");
        fs::rename(dir.join("kaynak_png.png"), &png).unwrap();
        fs::remove_file(bmp).unwrap();
        png
    }

    /// 32 bit BMP'ye çevirip (sol, sağ) orta pikselleri BGR olarak okur.
    #[cfg(windows)]
    fn pikseller(yol: &Path, en: u32) -> ([u8; 3], [u8; 3]) {
        let s = crate::gorsel::donustur(yol, "bmp", None).unwrap();
        assert_eq!(s.eski.0, en);
        let veri = u32::from_le_bytes(s.bayt[10..14].try_into().unwrap()) as usize;
        let derinlik = u16::from_le_bytes(s.bayt[28..30].try_into().unwrap()) as usize / 8;
        let satir = (en as usize * derinlik).div_ceil(4) * 4 * (s.eski.1 as usize / 2);
        let oku = |x: u32| {
            let i = veri + satir + x as usize * derinlik;
            [s.bayt[i], s.bayt[i + 1], s.bayt[i + 2]]
        };
        (oku(en / 4), oku(en * 3 / 4))
    }

    #[cfg(windows)]
    fn yakin(a: [u8; 3], b: [u8; 3]) -> bool {
        a.iter().zip(b).all(|(x, y)| x.abs_diff(y) <= 4)
    }

    #[test]
    #[cfg(windows)]
    fn gorsel_png_jpg_saydamligi_beyaza_cevirir() {
        let tmp = GeciciKlasor::yeni("gorsel çığ'ı");
        let png = saydam_png(tmp.yol(), 64, 32);
        let once = fs::read(&png).unwrap();

        let m = gorsel_isle(&png, GorselIslem::Jpg).unwrap();
        let jpg = tmp.yol().join("saydam görsel_jpg.jpg");
        assert_eq!(m, format!("**Görsel JPG'ye dönüştürüldü:** `{}` (64x32->64x32)", jpg.display()));
        assert!(fs::read(&jpg).unwrap().starts_with(&[0xff, 0xd8]));
        let (sol, sag) = pikseller(&jpg, 64);
        assert!(yakin(sol, [0, 0, 255]), "{sol:?}");
        assert!(yakin(sag, [255, 255, 255]), "{sag:?}");

        // İkinci çağrı var olanın üstüne yazmaz, kaynak değişmez.
        gorsel_isle(&png, GorselIslem::Jpg).unwrap();
        assert!(tmp.yol().join("saydam görsel_jpg_1.jpg").is_file());
        assert_eq!(fs::read(&png).unwrap(), once);
    }

    #[test]
    #[cfg(windows)]
    fn gorsel_olcekleme_boyutu_ve_saydamligi_korur() {
        let tmp = GeciciKlasor::yeni("gorsel_olcek");
        let png = saydam_png(tmp.yol(), 101, 61);

        let m = gorsel_isle(&png, GorselIslem::Kucult(40)).unwrap();
        assert!(m.starts_with("**Görsel küçültüldü (40 px):**") && m.ends_with("(101x61->40x24)"), "{m}");
        let b = fs::read(tmp.yol().join("saydam görsel_40px.png")).unwrap();
        // PNG IHDR: en, boy, 8 bit, RGBA
        assert_eq!(&b[16..26], &[0, 0, 0, 40, 0, 0, 0, 24, 8, 6]);

        // Zaten o genişlikte ya da dar olan büyütülmez.
        let once = fs::read_dir(tmp.yol()).unwrap().count();
        for g in [101, 150] {
            let m = gorsel_isle(&png, GorselIslem::Kucult(g)).unwrap();
            assert!(m.contains("zaten küçük (101 piksel"), "{m}");
        }
        assert_eq!(fs::read_dir(tmp.yol()).unwrap().count(), once);
    }

    #[test]
    #[cfg(windows)]
    fn gorsel_bozuk_dosyada_hata_verir_ve_cikti_birakmaz() {
        let tmp = GeciciKlasor::yeni("gorsel_bozuk");
        let bozuk = tmp.yol().join("bozuk.png");
        fs::write(&bozuk, b"bu bir gorsel degil").unwrap();
        for islem in [GorselIslem::Png, GorselIslem::Jpg, GorselIslem::Kucult(10)] {
            let e = gorsel_isle(&bozuk, islem).unwrap_err();
            assert!(e.contains("Görsel açılamadı"), "{e}");
        }
        fs::write(&bozuk, b"").unwrap();
        assert!(gorsel_isle(&bozuk, GorselIslem::Png).is_err());
        assert_eq!(fs::read_dir(tmp.yol()).unwrap().count(), 1);
    }

    #[test]
    #[cfg(windows)]
    fn gorsel_yazici_var_olan_dosyaya_dokunmaz() {
        let tmp = GeciciKlasor::yeni("gorsel_yaz");
        let hedef = tmp.yol().join("var.png");
        fs::write(&hedef, b"eski").unwrap();
        let e = yeni_dosyaya_yaz(&hedef, b"yeni").unwrap_err();
        assert_eq!(e.kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&hedef).unwrap(), b"eski");
    }
}
