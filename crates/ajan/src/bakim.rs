//! Bilgisayar bakimi (`/bakim`, `/bakim disk [C:|klasör]`, `/bakim temizle`): yerel ve modelsiz.
//! Yavasligin nedenlerini ve diski ne doldurdugunu yalniz okuyarak bulur; hicbir programi kapatmaz.
//! Temizleme yalniz kullanicinin Temp klasorundeki eski ogeleri, onayla, Geri Donusum Kutusu'na tasir.
pub(crate) mod cop;
pub(crate) mod olcum;
mod tara;

use guvenlik::fold;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const TEMP_YAS: Duration = Duration::from_secs(7 * 86_400);
const GB: u64 = 1 << 30;

#[derive(Debug, Clone, Default)]
struct Program {
    ad: String,
    /// Yukun cogu bu alt programdaysa.
    icinde: Option<String>,
    /// Butun islemcinin yuzdesi.
    cpu: f64,
    bellek: u64,
    /// Saniyede okunup yazilan bayt.
    disk: u64,
    adet: usize,
}

#[derive(Debug, Clone, Default)]
struct DiskYuk {
    harf: String,
    mesgul: f64,
    kuyruk: u32,
    gecikme_ms: f64,
}

#[derive(Default)]
struct Olcum {
    cpu: f64,
    programlar: Vec<Program>,
    ram: u64,
    ram_bos: u64,
    ayrilan: u64,
    ayrilan_sinir: u64,
    /// Saniyede diskten okunan bellek sayfasi.
    sayfa_hatasi: u64,
    diskler: Vec<DiskYuk>,
    doluluk: Vec<crate::sistem::DiskBilgi>,
    gpu: Option<crate::sistem::GpuBilgi>,
    pilde: bool,
    acilis: Vec<String>,
    yeniden: bool,
    acik_gun: f64,
    olculemeyen: Vec<&'static str>,
}

fn boy(b: u64) -> String {
    let (n, birim) = match b {
        GB.. => (b as f64 / GB as f64, "GB"),
        1_048_576.. => (b as f64 / 1_048_576.0, "MB"),
        _ => (b as f64 / 1024.0, "KB"),
    };
    if n >= 10.0 || birim == "KB" { format!("{n:.0} {birim}") } else { format!("{n:.1} {birim}").replace('.', ",") }
}

fn binlik(n: u64) -> String {
    let s = n.to_string();
    let mut o = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            o.push('.');
        }
        o.push(c);
    }
    o
}

fn sistem_surucusu() -> String {
    std::env::var("SystemDrive").ok().filter(|s| s.len() == 2).unwrap_or_else(|| "C:".into()).to_uppercase()
}

#[cfg(windows)]
fn bilinen(id: &windows::core::GUID) -> Option<PathBuf> {
    use windows::Win32::UI::Shell::{SHGetKnownFolderPath, KF_FLAG_DEFAULT};
    unsafe {
        let p = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let s = p.to_string();
        windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as *const _));
        s.ok().map(PathBuf::from)
    }
}

/// Surec adinin herkesin anlayacagi hali.
fn tanidik(ad: &str) -> String {
    match ad {
        "msmpeng" => "Windows virüs taraması",
        "tiworker" | "trustedinstaller" => "Windows güncellemesi",
        "svchost" => "Windows hizmetleri",
        "searchindexer" | "searchprotocolhost" | "searchhost" => "Windows araması",
        "memory compression" => "bellek sıkıştırma (bellek azlığının belirtisi)",
        "vmmem" | "vmmemwsl" | "vmwp" => "sanal makine / WSL",
        "dwm" => "pencere yöneticisi (dwm)",
        "explorer" => "Dosya Gezgini",
        "system" => "Windows çekirdeği ve sürücüler",
        "chrome" => "Chrome",
        "msedge" => "Edge",
        "opera" => "Opera",
        "msedgewebview2" => "WebView2",
        _ => return ad.into(),
    }.into()
}

fn program_adi(p: &Program) -> String {
    match &p.icinde {
        Some(i) => format!("{} (en çok {})", tanidik(&p.ad), tanidik(i)),
        None => tanidik(&p.ad),
    }
}

/// En buyuk `n` program; `pay` esigin altindaysa atlanir.
fn en_ustler(o: &Olcum, n: usize, pay: impl Fn(&Program) -> f64, esik: f64, yaz: impl Fn(&Program) -> String) -> String {
    let mut l: Vec<&Program> = o.programlar.iter().filter(|p| pay(p) >= esik).collect();
    l.sort_by(|a, b| pay(b).total_cmp(&pay(a)));
    l.iter().take(n).map(|p| format!("{} {}", program_adi(p), yaz(p))).collect::<Vec<_>>().join(", ")
}

/// (onem, neden, ne yapilabilir); onemliden onemsize, en cok 5.
fn nedenler(o: &Olcum) -> Vec<(u32, String, String)> {
    let mut l: Vec<(u32, String, String)> = Vec::new();
    let mut ekle = |onem: u32, neden: String, oneri: &str| l.push((onem, neden, oneri.to_string()));

    let agir = o.programlar.iter().max_by(|a, b| a.cpu.total_cmp(&b.cpu));
    if o.cpu >= 60.0 || agir.is_some_and(|a| a.cpu >= 25.0) {
        let kim = en_ustler(o, 3, |p| p.cpu, 3.0, |p| format!("%{:.0}", p.cpu));
        let windows = agir.is_some_and(|a| [Some(&a.ad), a.icinde.as_ref()].into_iter().flatten().any(|x| matches!(x.as_str(), "msmpeng" | "tiworker" | "trustedinstaller" | "searchindexer" | "svchost" | "system")));
        ekle(
            if o.cpu >= 85.0 { 90 } else if o.cpu >= 60.0 { 60 } else { 45 },
            format!("İşlemci %{:.0} yükte. En çok kullanan: {}", o.cpu, if kim.is_empty() { "tek bir program değil, birçok küçük iş".into() } else { kim }),
            if windows { "Windows'un kendi işi; bilgisayar fişteyken bitmesini bekle, çoğu yarım saatte biter." } else { "İşi bitene kadar bekle ya da kullanmıyorsan programı kendi menüsünden kapat." },
        );
    }

    if o.ram > 0 {
        let dolu = 100.0 - o.ram_bos as f64 * 100.0 / o.ram as f64;
        let ayrilan = o.ayrilan as f64 * 100.0 / o.ayrilan_sinir.max(1) as f64;
        // Diskten sayfa okunmasi tek basina normaldir; bellek de doluysa takilma yapar.
        let takas = o.sayfa_hatasi >= 1000 && dolu >= 75.0;
        if dolu >= 85.0 || ayrilan >= 90.0 || takas {
            let kim = en_ustler(o, 3, |p| p.bellek as f64, 200.0 * 1_048_576.0, |p| boy(p.bellek));
            let kim = if kim.is_empty() { "tek bir program değil, birçok küçük iş".into() } else { kim };
            ekle(
                if dolu >= 92.0 || ayrilan >= 90.0 { 95 } else { 70 } + if takas { 4 } else { 0 },
                format!(
                    "Bellek %{dolu:.0} dolu ({} boş){}. En çok kullanan: {kim}", boy(o.ram_bos),
                    if takas { ", Windows eksik belleği diskten tamamlıyor" } else if ayrilan >= 90.0 { ", sanal bellek de dolmak üzere" } else { "" }
                ),
                "Kullanmadığın sekmeleri ve programları kapat.",
            );
        }
    }

    let sistem = sistem_surucusu();
    if let Some(d) = o.doluluk.iter().find(|d| d.id == sistem) {
        let oran = d.bos_gb * 100.0 / d.toplam_gb.max(1.0);
        if oran < 10.0 || d.bos_gb < 20.0 {
            ekle(
                if oran < 2.0 || d.bos_gb < 5.0 { 85 } else if oran < 5.0 { 62 } else { 50 },
                format!("{} diski neredeyse dolu: {:.0} GB'tan {:.0} GB boş (%{oran:.0})", d.id, d.toplam_gb, d.bos_gb),
                "\"diskimi ne dolduruyor\" yaz, neyin yer kapladığını göstereyim.",
            );
        }
    }

    if let Some(d) = o.diskler.iter().max_by(|a, b| a.mesgul.total_cmp(&b.mesgul)).filter(|d| d.mesgul >= 50.0) {
        let kim = en_ustler(o, 2, |p| p.disk as f64, 1_048_576.0, |p| format!("{}/sn", boy(p.disk)));
        ekle(
            if d.mesgul >= 80.0 { 80 } else { 48 },
            format!(
                "{} diski %{:.0} meşgul (kuyrukta {} iş, işlem başına {:.0} ms){}", d.harf, d.mesgul, d.kuyruk, d.gecikme_ms,
                if kim.is_empty() { String::new() } else { format!(". En çok okuyup yazan: {kim}") }
            ),
            "Kopyalama, indirme ya da güncelleme varsa bitmesini bekle.",
        );
    }

    if let Some(g) = &o.gpu {
        if g.sicaklik_c >= 80 {
            ekle(if g.sicaklik_c >= 87 { 78 } else { 52 }, format!("Ekran kartı {}°C; ısınınca kendini yavaşlatır", g.sicaklik_c), "Hava deliklerini aç, sert bir yüzeye koy, tozunu aldır.");
        }
        if g.kullanim_yuzde >= 90 {
            ekle(46, format!("Ekran kartı %{} yükte", g.kullanim_yuzde), "Oyun, video işleme ya da yerel yapay zeka çalışıyorsa bitince düzelir.");
        }
        let v = crate::sistem::vram_yuzde(g);
        if v >= 90 {
            ekle(42, format!("Ekran kartı belleği %{v} dolu"), "Yerel yapay zeka modeli yüklüyse \"ekran kartını boşalt\" yaz.");
        }
    }
    if o.pilde {
        ekle(35, "Bilgisayar pilde çalışıyor; Windows hızı kısar".into(), "Fişe tak.");
    }
    if o.yeniden {
        ekle(40, "Güncelleme bitmek için yeniden başlatma bekliyor".into(), "İşlerini kaydedip yeniden başlat.");
    }
    if o.acik_gun >= 7.0 {
        ekle(
            if o.acik_gun >= 14.0 { 44 } else { 32 },
            format!("Bilgisayar {:.0} gündür yeniden başlatılmamış", o.acik_gun),
            "Başlat menüsünden Yeniden başlat'ı seç; yalnız kapatıp açmak hızlı başlatma yüzünden aynı işi görmeyebilir.",
        );
    }
    if o.acilis.len() >= 8 {
        let ad = o.acilis.iter().take(6).cloned().collect::<Vec<_>>().join(", ");
        ekle(
            if o.acilis.len() >= 15 { 41 } else { 30 },
            format!("Açılışta {} program başlıyor: {ad}{}", o.acilis.len(), if o.acilis.len() > 6 { "…" } else { "" }),
            "Görev Yöneticisi > Başlangıç uygulamaları'ndan gerekmeyenleri devre dışı bırak.",
        );
    }
    l.sort_by_key(|x| std::cmp::Reverse(x.0));
    l.truncate(5);
    l
}

fn yavas_metni(o: &Olcum) -> String {
    let l = nedenler(o);
    let mut m = match l.first() {
        None => "**Şu an bilgisayarı yavaşlatan bir şey görmedim.**".to_string(),
        Some((n, ..)) if *n < 45 => "**Şu an belirgin bir tıkanma yok**; etkisi olabilecekler:".into(),
        _ => "**Bilgisayarı yavaşlatanlar** (en önemlisi üstte):".into(),
    };
    for (i, (_, neden, oneri)) in l.iter().enumerate() {
        m += &format!("\n{}. {neden}.\n   → {oneri}", i + 1);
    }
    let mut olcu = format!("\n\nÖlçülen: işlemci %{:.0}", o.cpu);
    if o.ram > 0 {
        olcu += &format!(", bellek %{:.0}", 100.0 - o.ram_bos as f64 * 100.0 / o.ram as f64);
    }
    for d in &o.diskler {
        olcu += &format!(", {} meşguliyeti %{:.0}", d.harf, d.mesgul);
    }
    if let Some(g) = &o.gpu {
        olcu += &format!(", ekran kartı %{} ve {}°C", g.kullanim_yuzde, g.sicaklik_c);
    }
    m += &olcu;
    m += ".";
    if !o.olculemeyen.is_empty() {
        m += &format!("\nÖlçemediğim: {}.", o.olculemeyen.join(", "));
    }
    m + "\nBu bir anlık ölçüm; yavaşlık gelip geçiyorsa yavaşladığı anda yeniden sor."
}

/// "Bilgisayarım neden yavaş?": yaklasik iki saniyelik olcum.
#[cfg(windows)]
pub fn yavas(iptal: &dyn Fn() -> bool, durum: &dyn Fn(&str)) -> String {
    durum("Bilgisayar ölçülüyor…");
    olcum::olc(iptal).map_or_else(|e| format!("Ölçüm yapılamadı: {e}"), |o| yavas_metni(&o))
}

#[cfg(not(windows))]
pub fn yavas(_: &dyn Fn() -> bool, _: &dyn Fn(&str)) -> String {
    "Yavaşlık ölçümü yalnız Windows'ta var.".into()
}

#[cfg(not(windows))]
pub fn disk(_: &str, _: &dyn Fn() -> bool, _: &dyn Fn(&str)) -> String {
    "Disk taraması yalnız Windows'ta var.".into()
}

#[cfg(not(windows))]
pub fn temizle(_: &dyn Fn(&str) -> bool, _: &dyn Fn() -> bool, _: &dyn Fn(&str)) -> String {
    "Geçici dosya temizliği yalnız Windows'ta var.".into()
}

/// "C:", "c", "D:\" -> "C:"; klasorse None.
fn surucu(s: &str) -> Option<String> {
    let s = s.trim().trim_matches('"').trim_end_matches(['\\', '/']).trim_end_matches(':');
    (s.len() == 1 && s.as_bytes()[0].is_ascii_alphabetic()).then(|| format!("{}:", s.to_uppercase()))
}

/// Diski ya da klasoru neyin doldurdugu. Bos yol: Windows'un surucusu.
#[cfg(windows)]
pub fn disk(yol: &str, iptal: &dyn Fn() -> bool, durum: &dyn Fn(&str)) -> String {
    let harf = if yol.trim().is_empty() { Some(sistem_surucusu()) } else { surucu(yol) };
    let kok = match &harf {
        Some(h) => PathBuf::from(format!("{h}\\")),
        None => match crate::araclar::klasor_coz(yol) {
            Ok(k) => k,
            Err(e) => return e,
        },
    };
    durum(&format!("{} taranıyor…", kok.display()));
    match tara::tara(&kok, iptal, durum) {
        Ok(t) => disk_metni(&t, harf.as_deref()),
        Err(e) => e,
    }
}

#[cfg(windows)]
fn disk_metni(t: &tara::Tarama, harf: Option<&str>) -> String {
    use windows::Win32::UI::Shell::{FOLDERID_Downloads, FOLDERID_Windows};
    let toplam = t.dugumler[0].boy;
    let bilgi = harf.and_then(|h| crate::sistem::diskler_sorgula().into_iter().find(|d| d.id == h));
    let mut m = match &bilgi {
        Some(d) => format!("**{}** {:.0} GB'ın {:.0} GB'ı dolu, {:.0} GB boş.", d.id, d.toplam_gb, d.toplam_gb - d.bos_gb, d.bos_gb),
        None => format!("**`{}`** toplam {} tutuyor.", t.yol(0).display(), boy(toplam)),
    };
    m += &format!(" {} dosyaya baktım.", binlik(t.dosya_sayisi));

    let mut ust: Vec<&tara::Dugum> = t.dugumler.iter().skip(1).filter(|d| d.ust == 0 && d.boy * 50 >= toplam && d.boy > 0).collect();
    ust.sort_by_key(|d| std::cmp::Reverse(d.boy));
    if ust.len() > 1 {
        m += &format!("\nGenel dağılım: {}.", ust.iter().take(6).map(|d| format!("`{}` {}", d.ad.to_string_lossy(), boy(d.boy))).collect::<Vec<_>>().join(", "));
    }

    let agir = tara::agir_klasorler(t, (toplam / 60).max(100 << 20));
    if !agir.is_empty() {
        m += "\n\n**En çok yer tutan klasörler** (alt klasörü ayrıca yazıldıysa onun boyu düşüldü):";
        for (i, b, kalan) in agir.iter().take(12) {
            let y = t.yol(*i);
            let kutu = y.file_name().is_some_and(|a| a.eq_ignore_ascii_case("$recycle.bin"));
            m += &format!("\n- {}: `{}`{}", boy(*b), y.display(), if kutu { " (Geri Dönüşüm Kutusu)" } else if *kalan { " (geri kalanı)" } else { "" });
        }
    }
    if !t.dosyalar.is_empty() {
        m += "\n\n**En büyük dosyalar:**";
        for (b, y) in t.dosyalar.iter().take(8) {
            m += &format!("\n- {}: `{}`{}", boy(*b), y.display(), dosya_notu(y));
        }
    }

    let mut acilir: Vec<(u64, String)> = Vec::new();
    let mut klasor = |y: Option<PathBuf>, ad: &str| {
        if let Some(b) = y.and_then(|y| t.bul(&y)).map(|i| t.dugumler[i].boy) {
            acilir.push((b, ad.to_string()));
        }
    };
    klasor(temp_kok().ok(), "Geçici dosyalar (Temp): \"geçici dosyaları temizle\" yaz");
    let win = bilinen(&FOLDERID_Windows);
    klasor(win.as_ref().map(|w| w.join("Temp")), "Windows'un geçici dosyaları: Ayarlar > Sistem > Depolama > Geçici dosyalar");
    klasor(win.map(|w| w.join(r"SoftwareDistribution\Download")), "İndirilmiş Windows güncellemeleri: aynı yerden");
    for (b, ad) in tarayici_onbellekleri(t) {
        acilir.push((b, format!("{ad} önbelleği: tarayıcının \"tarama verilerini temizle\" ekranından")));
    }
    if let Some((b, n)) = bilinen(&FOLDERID_Downloads).filter(|k| tara::goreli(k, &t.yol(0)).is_some()).map(|k| eski_kurulumlar(&k)) {
        acilir.push((b, format!("İndirilenler'de 30 günden eski {n} kurulum dosyası: kurduysan silebilirsin")));
    }
    if let Some(b) = harf.and_then(cop::kutu_boyu) {
        acilir.push((b, "Geri Dönüşüm Kutusu: masaüstündeki simgeye sağ tıkla > Geri Dönüşüm Kutusu'nu boşalt".into()));
    }
    acilir.retain(|a| a.0 >= 50 << 20);
    acilir.sort_by(|a, b| b.cmp(a));
    if !acilir.is_empty() {
        m += "\n\n**Yer açılabilecekler** (ben silmedim):";
        for (b, ad) in &acilir {
            m += &format!("\n- {}: {ad}", boy(*b));
        }
    }

    if t.bulut > 0 {
        m += &format!("\n\n{} öge yalnız bulutta duruyor; diskte yer tutmadığı için saymadım ve indirmedim.", binlik(t.bulut));
    }
    if t.kapali > 0 {
        let ornek = t.kapali_ornek.iter().min_by_key(|y| y.as_os_str().len()).map(|y| format!(" (ör. `{}`)", y.display())).unwrap_or_default();
        m += &format!("\n\n{} klasöre iznim olmadığı için bakamadım{ornek}.", binlik(t.kapali as u64));
    }
    if let Some(d) = bilgi {
        let gorunmeyen = ((d.toplam_gb - d.bos_gb) * GB as f64) as i64 - toplam as i64;
        if gorunmeyen > (2 * GB) as i64 {
            m += &format!(" Dolu alanın {} kadarını göremedim: bu klasörler, geri yükleme noktaları ve Windows'un kendi kayıtları.", boy(gorunmeyen as u64));
        }
    }
    m
}

fn dosya_notu(y: &Path) -> &'static str {
    let ad = y.file_name().map(|a| a.to_string_lossy().to_lowercase()).unwrap_or_default();
    match ad.as_str() {
        "pagefile.sys" | "swapfile.sys" => " (Windows'un sanal belleği, silinmez)",
        "hiberfil.sys" => " (hazırda bekletme, silinmez)",
        _ if ad.ends_with(".vhdx") => " (sanal disk: WSL, Docker ya da sanal makine; elle silme)",
        _ => "",
    }
}

/// Tarayici basina onbellek boyu. Profil ve cerez gibi kisisel veriler sayilmaz.
#[cfg(windows)]
fn tarayici_onbellekleri(t: &tara::Tarama) -> Vec<(u64, &'static str)> {
    use windows::Win32::UI::Shell::{FOLDERID_LocalAppData, FOLDERID_RoamingAppData};
    const ONBELLEK: [&str; 5] = ["Cache", "Code Cache", "GPUCache", "CacheStorage", "cache2"];
    let (yerel, gezen) = (bilinen(&FOLDERID_LocalAppData), bilinen(&FOLDERID_RoamingAppData));
    let mut o: Vec<(u64, &'static str)> = Vec::new();
    for (kok, alt, ad) in [
        (&yerel, r"Google\Chrome\User Data", "Chrome"),
        (&yerel, r"Microsoft\Edge\User Data", "Edge"),
        (&yerel, r"BraveSoftware\Brave-Browser\User Data", "Brave"),
        (&yerel, "Opera Software", "Opera"),
        (&gezen, "Opera Software", "Opera"),
        (&yerel, r"Mozilla\Firefox\Profiles", "Firefox"),
    ] {
        let Some(k) = kok.as_ref().and_then(|k| t.bul(&k.join(alt))) else { continue };
        // Icinde olunan klasorler; sayilan onbellegin alti yeniden sayilmaz.
        let mut icinde = std::collections::HashSet::from([k as u32]);
        let mut b = 0;
        for (i, d) in t.dugumler.iter().enumerate().skip(k + 1).filter(|(_, d)| d.ust as usize >= k) {
            if icinde.contains(&d.ust) {
                if ONBELLEK.iter().any(|a| d.ad.eq_ignore_ascii_case(a)) {
                    b += d.boy;
                } else {
                    icinde.insert(i as u32);
                }
            }
        }
        match o.iter_mut().find(|x| x.1 == ad) {
            Some(x) => x.0 += b,
            None => o.push((b, ad)),
        }
    }
    o
}

/// Klasorun kendisindeki 30 gunden eski kurulum dosyalari.
fn eski_kurulumlar(k: &Path) -> (u64, usize) {
    let sinir = SystemTime::now() - Duration::from_secs(30 * 86_400);
    let (mut b, mut n) = (0, 0);
    for g in std::fs::read_dir(k).into_iter().flatten().flatten() {
        let ad = g.file_name().to_string_lossy().to_lowercase();
        let Ok(m) = g.metadata() else { continue };
        let kurulum = [".exe", ".msi", ".msix", ".msixbundle", ".appx", ".appxbundle"].iter().any(|u| ad.ends_with(u));
        if m.is_file() && kurulum && en_yeni(&m).is_some_and(|z| z < sinir) && !bulutta(&m) {
            b += m.len();
            n += 1;
        }
    }
    (b, n)
}

#[cfg(windows)]
fn nitelik(m: &std::fs::Metadata) -> u32 {
    std::os::windows::fs::MetadataExt::file_attributes(m)
}

#[cfg(not(windows))]
fn nitelik(_: &std::fs::Metadata) -> u32 {
    0
}

fn bulutta(m: &std::fs::Metadata) -> bool {
    nitelik(m) & (0x4_0000 | 0x40_0000 | 0x1000) != 0
}

/// Arsivden cikan dosya eski tarih tasir; diske ne zaman geldigi olusturma zamanindan anlasilir.
fn en_yeni(m: &std::fs::Metadata) -> Option<SystemTime> {
    m.modified().ok()?.max(m.created().ok()?).into()
}

/// Kullanicinin Temp klasorunun gercek yeri. TEMP yanlis bir yeri gosteriyorsa hata.
fn temp_kok() -> Result<PathBuf, String> {
    temp_denetle(&std::env::temp_dir(), std::env::var_os("USERPROFILE").map(PathBuf::from).as_deref())
}

fn temp_denetle(t: &Path, profil: Option<&Path>) -> Result<PathBuf, String> {
    let g = std::fs::canonicalize(t).map_err(|e| format!("Geçici dosya klasörü bulunamadı: {e}"))?;
    let duz = sade_yol(&g);
    let ad = duz.file_name().map(|a| a.to_string_lossy().to_lowercase()).unwrap_or_default();
    let profil_ustu = profil.is_some_and(|p| std::fs::canonicalize(p).is_ok_and(|p| p.starts_with(&g)));
    if !matches!(ad.as_str(), "temp" | "tmp") || profil_ustu {
        return Err(format!("`{}` geçici dosya klasörüne benzemiyor; dokunmadım.", duz.display()));
    }
    Ok(duz)
}

/// `\\?\C:\x` -> `C:\x`
pub(crate) fn sade_yol(y: &Path) -> PathBuf {
    y.to_str().and_then(|s| s.strip_prefix(r"\\?\")).filter(|s| s.as_bytes().get(1) == Some(&b':')).map_or_else(|| y.to_path_buf(), PathBuf::from)
}

/// Temp'in dogrudan altindaki oge; klasorse icindeki her sey eski ve bosta demektir.
#[derive(Debug, Clone, PartialEq)]
struct Oge {
    yol: PathBuf,
    boy: u64,
    dosya: usize,
}

/// Dosya baska programda acik ya da calisiyor mu? Calisan exe/dll yazmaya acilmaz.
fn bosta(yol: &Path) -> bool {
    let mut a = std::fs::OpenOptions::new();
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // GENERIC_WRITE | DELETE; paylasim yok; baglantiyi izleme
        a.access_mode(0x4000_0000 | 0x1_0000).share_mode(0).custom_flags(0x0020_0000);
    }
    #[cfg(not(windows))]
    a.write(true);
    a.open(yol).is_ok()
}

/// Ogenin tamami eski, bosta ve baglantisizsa boyu; degilse None.
fn olc_oge(yol: &Path, sinir: SystemTime, iptal: &dyn Fn() -> bool) -> Option<Oge> {
    let mut o = Oge { yol: yol.to_path_buf(), boy: 0, dosya: 0 };
    let mut sira = vec![yol.to_path_buf()];
    while let Some(y) = sira.pop() {
        if iptal() {
            return None;
        }
        let m = std::fs::symlink_metadata(&y).ok()?;
        // Yonlendirme (junction, simge baglanti, bulut) iceren klasore hic dokunulmaz.
        if m.is_symlink() || nitelik(&m) & 0x400 != 0 || bulutta(&m) || en_yeni(&m)? >= sinir {
            return None;
        }
        if m.is_dir() {
            for g in std::fs::read_dir(&y).ok()? {
                sira.push(g.ok()?.path());
            }
        } else {
            if !bosta(&y) {
                return None;
            }
            o.boy += m.len();
            o.dosya += 1;
        }
    }
    (o.dosya > 0).then_some(o)
}

/// Silinebilecek ogeler ve atlanan oge sayisi.
fn temp_plani(kok: &Path, sinir: SystemTime, iptal: &dyn Fn() -> bool) -> Result<(Vec<Oge>, usize), String> {
    let gercek = std::fs::canonicalize(kok).map_err(|e| format!("Geçici dosya klasörü okunamadı: {e}"))?;
    let (mut l, mut atlanan) = (Vec::new(), 0);
    for g in std::fs::read_dir(kok).map_err(|e| format!("Geçici dosya klasörü okunamadı: {e}"))?.flatten() {
        if iptal() {
            return Err("Durduruldu.".into());
        }
        // Calisan Claude oturumlarinin calisma alani.
        if g.file_name().eq_ignore_ascii_case("claude") {
            continue;
        }
        let icinde = |o: &Oge| std::fs::canonicalize(&o.yol).is_ok_and(|y| y.parent() == Some(&gercek));
        match olc_oge(&g.path(), sinir, iptal).filter(icinde) {
            Some(o) => l.push(o),
            None => atlanan += 1,
        }
    }
    l.sort_by(|a, b| b.boy.cmp(&a.boy));
    Ok((l, atlanan))
}

type Tasi<'a> = dyn Fn(&[PathBuf]) -> Result<(), String> + 'a;

fn temizle_ic(kok: &Path, sigan: u64, tasi: &Tasi, onayla: &dyn Fn(&str) -> bool, iptal: &dyn Fn() -> bool, durum: &dyn Fn(&str)) -> Result<String, String> {
    durum("Geçici dosyalara bakılıyor…");
    let sinir = SystemTime::now() - TEMP_YAS;
    let (hepsi, atlanan) = temp_plani(kok, sinir, iptal)?;
    // Kutu tasarsa Windows icindeki en eski dosyalari kalici siler; o yuzden sigdigi kadari tasinir.
    let (mut l, mut boyu, mut sigmayan) = (Vec::new(), 0u64, 0u64);
    for o in hepsi {
        if boyu + o.boy <= sigan {
            boyu += o.boy;
            l.push(o);
        } else {
            sigmayan += o.boy;
        }
    }
    let tasma = if sigmayan > 0 { format!("\n{} daha var ama Geri Dönüşüm Kutusu'na sığmıyor; kutuyu boşaltıp yeniden dene.", boy(sigmayan)) } else { String::new() };
    if l.is_empty() {
        return Ok(format!("Temizlenecek eski geçici dosya yok; {atlanan} öge yeni ya da kullanımda.{tasma}"));
    }
    let dosya: usize = l.iter().map(|o| o.dosya).sum();
    let ornek: Vec<String> = l.iter().take(5).map(|o| format!("- {} ({})", o.yol.file_name().unwrap_or_default().to_string_lossy(), boy(o.boy))).collect();
    let soru = format!(
        "{} klasöründeki 7 günden eski {} dosya ({} öge, {}) Geri Dönüşüm Kutusu'na taşınsın mı?\nEn büyükleri:\n{}\nYeni ve kullanımdaki {atlanan} öge kalır. Yer, Geri Dönüşüm Kutusu'nu sen boşaltınca açılır.{tasma}",
        kok.display(), binlik(dosya as u64), l.len(), boy(boyu), ornek.join("\n")
    );
    if !onayla(&soru) {
        return Ok("Tamam, hiçbir dosyaya dokunmadım.".into());
    }
    durum("Geri Dönüşüm Kutusu'na taşınıyor…");
    // Onay beklerken yeniden kullanilmaya baslanan oge listeden duser.
    let l: Vec<Oge> = l.into_iter().filter(|o| olc_oge(&o.yol, sinir, iptal).as_ref() == Some(o)).collect();
    if iptal() {
        return Err("Durduruldu; hiçbir dosyaya dokunmadım.".into());
    }
    if l.is_empty() {
        return Ok("Onay beklerken dosyalar yeniden kullanılmaya başladı; hiçbirine dokunmadım.".into());
    }
    let sonuc = tasi(&l.iter().map(|o| o.yol.clone()).collect::<Vec<_>>());
    let (mut giden, mut n) = (0, 0);
    for o in l.iter().filter(|o| std::fs::symlink_metadata(&o.yol).is_err()) {
        giden += o.boy;
        n += o.dosya;
    }
    let kalan = l.iter().filter(|o| o.yol.exists()).count();
    let mut m = match (&sonuc, n) {
        (Err(e), 0) => return Err(e.clone()),
        _ => format!("**{} dosya ({}) Geri Dönüşüm Kutusu'na taşındı.** Yer henüz açılmadı: masaüstünde Geri Dönüşüm Kutusu'na sağ tıklayıp \"Geri Dönüşüm Kutusu'nu boşalt\"ı seç. Bir program eksik dosyadan yakınırsa oradan geri yükleyebilirsin.", binlik(n as u64), boy(giden)),
    };
    if let Err(e) = sonuc {
        m += &format!("\n{e}");
    } else if kalan > 0 {
        m += &format!("\n{kalan} öge taşınamadı, yerinde duruyor.");
    }
    Ok(m + &tasma)
}

/// Kullanicinin Temp klasorundeki 7 gunden eski ogeleri sorarak Geri Donusum Kutusu'na tasir.
#[cfg(windows)]
pub fn temizle(onayla: &dyn Fn(&str) -> bool, iptal: &dyn Fn() -> bool, durum: &dyn Fn(&str)) -> String {
    let is = || {
        let kok = temp_kok()?;
        let harf = kok.to_str().and_then(|k| surucu(k.get(..2)?)).ok_or("Geçici dosya klasörünün sürücüsü okunamadı.")?;
        let boyu = crate::sistem::diskler_sorgula().into_iter().find(|d| d.id == harf).map(|d| (d.toplam_gb * GB as f64) as u64)
            .ok_or("Geçici dosya klasörü çıkarılabilir ya da ağ sürücüsünde; dokunmadım.")?;
        let sigan = cop::bos_yer(&harf, boyu)?;
        temizle_ic(&kok, sigan, &|l| cop::tasi(l, iptal).map(|_| ()), onayla, iptal, durum)
    };
    is().unwrap_or_else(|e: String| e)
}

/// `/bakim`, `/bakim disk [C:|klasör]`, `/bakim temizle`
pub fn komut_isle(arg: &str, onayla: &dyn Fn(&str) -> bool, iptal: &dyn Fn() -> bool, durum: &dyn Fn(&str)) -> String {
    let arg = arg.trim();
    let (ilk, kalan) = arg.split_once(char::is_whitespace).unwrap_or((arg, ""));
    match (fold(ilk).as_str(), kalan.trim()) {
        ("" | "yavas", "") => yavas(iptal, durum),
        ("disk", k) => disk(k, iptal, durum),
        ("temizle", "") => temizle(onayla, iptal, durum),
        _ => "Kullanım: /bakim (neden yavaş), /bakim disk [C: | klasör] (diski ne dolduruyor), /bakim temizle (eski geçici dosyalar)".into(),
    }
}

/// "bilgisayarım neden yavaş?", "C diski neden dolu", "geçici dosyaları temizle"
pub fn cumle(metin: &str) -> Option<String> {
    let metin = metin.trim();
    if metin.starts_with('/') || metin.contains('\n') || metin.chars().count() > 120 {
        return None;
    }
    let f = fold(metin).replace(['’', '\''], "");
    let s: Vec<&str> = f.split_whitespace().map(|x| x.trim_matches(['.', ',', '!', '?'])).filter(|x| {
        !matches!(*x, "" | "lutfen" | "ajan" | "bu" | "kadar" | "acaba" | "simdi" | "hey" | "misin" | "benim" | "boyle")
    }).collect();
    // "Bu geçici dosyaları siler." istek degil, anlatimdir.
    let ister = |x: &str| f.contains("misin") || !matches!(x, "siler" | "temizler");
    const NEDEN: [&str; 4] = ["neden", "niye", "nicin", "niçin"];
    let pc = |x: &str| matches!(x, "bilgisayarim" | "bilgisayar" | "pc" | "pcm" | "laptop" | "laptopum");
    let yavas = |x: &str| matches!(x, "yavas" | "yavasladi" | "yavasliyor" | "kasiyor" | "takiliyor" | "donuyor");
    let sonuc = |s: &[&str]| match s {
        [y] | ["cok", y] => yavas(y),
        ["yavas" | "agir", "calisiyor"] | ["cok", "yavas" | "agir", "calisiyor"] => true,
        _ => false,
    };
    match &s[..] {
        [a, n, k @ ..] if pc(a) && NEDEN.contains(n) && sonuc(k) => return Some("/bakim".into()),
        [n, a, k @ ..] | [n, k @ .., a] if pc(a) && NEDEN.contains(n) && sonuc(k) => return Some("/bakim".into()),
        [a, k @ ..] if pc(a) && sonuc(k) => return Some("/bakim".into()),
        ["bilgisayarimi" | "bilgisayari" | "pcyi", "ne" | "neler", "yavaslatiyor"] => return Some("/bakim".into()),
        ["gecici", "dosyalari" | "dosyalarimi", x @ ("temizle" | "temizler" | "sil" | "siler")] | ["temp", "klasorunu", x @ ("temizle" | "temizler")] if ister(x) => return Some("/bakim temizle".into()),
        _ => {}
    }
    // "C diski…", "D: sürücümü…", "diskimi…"
    let (harf, k) = match &s[..] {
        // "o diski": isaret sifati.
        ["o", k @ ..] => (None, k),
        [h, k @ ..] if surucu(h).is_some() => (surucu(h), k),
        k => (None, k),
    };
    let nesne = |x: &str, l: &[&str]| l.contains(&x);
    let olur = match k {
        [d, "ne" | "neler", "dolduruyor" | "doldurmus" | "doldurdu" | "kapliyor"] => nesne(d, &["diski", "diskimi", "diskini", "surucusunu", "surucumu"]),
        [d, n, "dolu" | "doldu" | "doluyor" | "dolmus"] => nesne(d, &["disk", "diski", "diskim", "surucusu", "surucum"]) && NEDEN.contains(n),
        [d, "en", "cok", "ne", "yer", "kapliyor" | "tutuyor"] | [d, "ne", "yer", "kapliyor" | "tutuyor"] => nesne(d, &["diskte", "diskimde", "diskinde", "surucusunde"]),
        _ => false,
    };
    olur.then(|| harf.map_or("/bakim disk".into(), |h| format!("/bakim disk {h}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    pub(super) struct Klasor(pub PathBuf);
    impl Klasor {
        pub fn yeni(ad: &str) -> Self {
            let d = std::env::temp_dir().join(format!("ajan-bakim-{ad}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(&d).unwrap();
            Self(sade_yol(&std::fs::canonicalize(d).unwrap()))
        }
    }
    impl Drop for Klasor {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn p(ad: &str, icinde: Option<&str>, cpu: f64, mb: u64, disk_mb: u64) -> Program {
        Program { ad: ad.into(), icinde: icinde.map(Into::into), cpu, bellek: mb << 20, disk: disk_mb << 20, adet: 1 }
    }

    #[test]
    fn nedenler_onem_sirasinda() {
        let o = Olcum {
            cpu: 92.0, programlar: vec![p("chrome", None, 12.0, 6000, 1), p("claude", Some("rustc"), 70.0, 3000, 90), p("x", None, 0.1, 10, 0)],
            ram: 16 * GB, ram_bos: GB, ayrilan: 10, ayrilan_sinir: 100, sayfa_hatasi: 5000,
            diskler: vec![DiskYuk { harf: "C:".into(), mesgul: 88.0, kuyruk: 4, gecikme_ms: 12.0 }],
            doluluk: vec![crate::sistem::DiskBilgi { id: sistem_surucusu(), bos_gb: 3.0, toplam_gb: 475.0 }],
            acilis: (0..20).map(|i| format!("p{i}")).collect(), acik_gun: 20.0, yeniden: true, ..Default::default()
        };
        let l = nedenler(&o);
        assert_eq!(l.len(), 5);
        assert!(l.windows(2).all(|w| w[0].0 >= w[1].0));
        assert!(l[0].1.starts_with("Bellek %94 dolu") && l[0].1.contains("diskten") && l[0].1.contains("Chrome 5,9 GB, claude (en çok rustc) 2,9 GB"), "{}", l[0].1);
        assert!(l[1].1.contains("claude (en çok rustc) %70, Chrome %12") && !l[1].1.contains("x %"), "{}", l[1].1);
        assert!(l[2].1.contains("neredeyse dolu"));
        assert!(l[3].1.contains("claude (en çok rustc) 90 MB/sn"));
        let m = yavas_metni(&Olcum { cpu: 5.0, olculemeyen: vec!["disk yoğunluğu"], ..Default::default() });
        assert!(m.contains("yavaşlatan bir şey görmedim") && m.contains("Ölçemediğim: disk yoğunluğu"));
        assert!(yavas_metni(&Olcum { acik_gun: 9.0, ..Default::default() }).contains("belirgin bir tıkanma yok"));
    }

    fn eskit(y: &Path) {
        let z = SystemTime::now() - Duration::from_secs(10 * 86_400);
        let mut a = std::fs::OpenOptions::new();
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            a.custom_flags(0x0200_0000);
        }
        let f = a.write(true).open(y).unwrap();
        let t = std::fs::FileTimes::new().set_modified(z);
        #[cfg(windows)]
        let t = std::os::windows::fs::FileTimesExt::set_created(t, z);
        f.set_times(t).unwrap();
    }

    /// Eski dosya, eski klasor, karisik klasor, acik dosya, claude ve junction iceren sahte Temp.
    fn sahte_temp(k: &Klasor) -> (PathBuf, std::fs::File) {
        let t = k.0.join("Temp");
        let yaz = |y: &str| {
            let y = t.join(y);
            std::fs::create_dir_all(y.parent().unwrap()).unwrap();
            std::fs::write(&y, [7u8; 2048]).unwrap();
            y
        };
        let eskiler = ["eski.txt", "klasor/a/b.txt", "klasor/c.txt", "karisik/eski.txt", "claude/x.txt", "acik.txt", "baglantili/x.txt", "acikli/x.txt"].map(yaz);
        yaz("karisik/yeni.txt");
        yaz("yeni.txt");
        // Eski tarihli dosyayi bugun cikaran arsiv: degistirme eski, olusturma yeni.
        let arsiv = yaz("arsivden.txt");
        std::fs::File::options().write(true).open(&arsiv).unwrap().set_modified(SystemTime::now() - Duration::from_secs(900 * 86_400)).unwrap();
        let hedef = k.0.join("belgeler");
        std::fs::create_dir_all(&hedef).unwrap();
        std::fs::write(hedef.join("onemli.txt"), "x").unwrap();
        eskit(&hedef.join("onemli.txt"));
        for b in [t.join("baglantili").join("j"), t.join("dogrudan")] {
            assert!(std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(b).arg(&hedef).output().unwrap().status.success());
        }
        eskiler.iter().for_each(|y| eskit(y));
        for d in ["klasor/a", "klasor", "karisik", "claude", "baglantili", "acikli"] {
            eskit(&t.join(d));
        }
        eskit(&hedef);
        let acik = std::fs::File::open(t.join("acik.txt")).unwrap();
        (t, acik)
    }

    #[cfg(windows)]
    #[test]
    fn temizleme_yalniz_eski_ve_bostakini_secer() {
        let k = Klasor::yeni("temp");
        let (t, _acik) = sahte_temp(&k);
        let calisan = std::fs::File::open(t.join("acikli/x.txt")).unwrap();
        let soru = RefCell::new(String::new());
        let giden = RefCell::new(Vec::new());
        let tasi = |l: &[PathBuf]| {
            giden.borrow_mut().extend(l.iter().map(|y| y.file_name().unwrap().to_string_lossy().into_owned()));
            for y in l {
                std::fs::rename(y, k.0.join(y.file_name().unwrap())).unwrap();
            }
            Ok(())
        };
        let yap = |sigan, evet: bool| temizle_ic(&t, sigan, &tasi, &|s| { *soru.borrow_mut() = s.into(); evet }, &|| false, &|_| {}).unwrap();
        assert!(yap(GB, false).contains("dokunmadım"));
        assert!(giden.borrow().is_empty());
        assert!(soru.borrow().contains("7 günden eski 3 dosya (2 öge, 6 KB)") && soru.borrow().contains("boşaltınca"), "{}", soru.borrow());
        // Kutuya yalniz biri sigiyor.
        assert!(yap(3000, false).contains("dokunmadım"));
        assert!(soru.borrow().contains("1 dosya (1 öge, 2 KB)") && soru.borrow().contains("4 KB daha var"));
        let m = yap(GB, true);
        assert!(m.contains("3 dosya (6 KB)") && m.contains("Yer henüz açılmadı"), "{m}");
        assert_eq!(*giden.borrow(), ["klasor", "eski.txt"]);
        for y in ["karisik/eski.txt", "claude/x.txt", "acik.txt", "baglantili/x.txt", "yeni.txt", "arsivden.txt", "acikli/x.txt"] {
            assert!(t.join(y).exists(), "{y}");
        }
        assert!(k.0.join("belgeler/onemli.txt").exists());
        assert!(yap(GB, true).starts_with("Temizlenecek eski geçici dosya yok"));
        drop(calisan);
    }

    #[cfg(windows)]
    #[test]
    fn onay_sirasinda_kullanilan_oge_tasinmaz() {
        let k = Klasor::yeni("yaris");
        let (t, _acik) = sahte_temp(&k);
        let n = Cell::new(0);
        let onayla = |_: &str| {
            std::fs::write(t.join("klasor/yeni.txt"), "x").unwrap();
            true
        };
        let r = temizle_ic(&t, GB, &|l| { n.set(l.len()); Err("olmadı".into()) }, &onayla, &|| false, &|_| {});
        assert_eq!((r.unwrap_err().as_str(), n.get()), ("olmadı", 2), "üç ögeden klasor düştü");
    }

    #[test]
    fn temp_disindaki_klasor_reddedilir() {
        let k = Klasor::yeni("kok");
        assert!(temp_denetle(&k.0, None).unwrap_err().contains("benzemiyor"));
        let t = k.0.join("Temp");
        std::fs::create_dir_all(t.join("ev")).unwrap();
        assert_eq!(temp_denetle(&t, Some(Path::new("C:\\Users"))).unwrap(), t);
        assert!(temp_denetle(&t, Some(&t.join("ev"))).is_err(), "profili icine alan klasor");
        assert!(temp_denetle(&t.join("yok"), None).is_err());
    }

    #[test]
    fn bicimler() {
        assert_eq!([boy(1536 << 20), boy(12 << 30), boy(5 << 19), boy(2048)], ["1,5 GB", "12 GB", "2,5 MB", "2 KB"]);
        assert_eq!(binlik(1234567), "1.234.567");
        assert_eq!(surucu("c:\\").as_deref(), Some("C:"));
        assert_eq!(surucu("ab"), None);
        let bos = |_: &str| -> bool { panic!("sorulmamalı") };
        assert!(komut_isle("sil hepsini", &bos, &|| false, &|_| {}).starts_with("Kullanım"));
        assert!(komut_isle("temizle C:\\", &bos, &|| false, &|_| {}).starts_with("Kullanım"));
    }

    #[test]
    fn cumleler() {
        for (m, k) in [
            ("Bilgisayarım neden yavaş?", "/bakim"),
            ("bilgisayar çok yavaşladı", "/bakim"),
            ("bilgisayarım niye bu kadar yavaş çalışıyor", "/bakim"),
            ("neden bilgisayarım yavaş", "/bakim"),
            ("bilgisayarımı ne yavaşlatıyor?", "/bakim"),
            ("bilgisayar neden kasıyor", "/bakim"),
            ("diskimi ne dolduruyor?", "/bakim disk"),
            ("C diski neden dolu", "/bakim disk C:"),
            ("D: sürücüsünü ne dolduruyor", "/bakim disk D:"),
            ("c diskini ne dolduruyor", "/bakim disk C:"),
            ("diskimde en çok ne yer kaplıyor", "/bakim disk"),
            ("disk neden doldu", "/bakim disk"),
            ("O disk neden doldu?", "/bakim disk"),
            ("geçici dosyaları temizle", "/bakim temizle"),
            ("geçici dosyaları temizler misin?", "/bakim temizle"),
        ] {
            assert_eq!(cumle(m).as_deref(), Some(k), "{m}");
        }
        for m in [
            "bilgisayarı kapat", "Bu geçici dosyaları siler.", "internet neden yavaş", "chrome neden yavaş", "bilgisayar", "bilgisayarım yavaş olunca haber ver", "diski temizle", "c diskini sil",
            "c diskini aç", "geçici dosyaları temizleme", "dosyaları temizle", "geri dönüşüm kutusunu boşalt", "neden", "usb diski neden dolu değil", "diskimi biçimlendir",
            "bilgisayarım neden yavaş diye ahmet'e yaz", "/bakim", "", "indirilenleri temizle", "geçici dosyaları temizle ve bilgisayarı kapat",
        ] {
            assert_eq!(cumle(m), None, "{m}");
        }
    }

    #[test]
    #[ignore]
    fn canli_yavas() {
        let b = std::time::Instant::now();
        let m = yavas(&|| false, &|d| println!("{d}"));
        println!("{m}\n-- {:?}", b.elapsed());
        #[cfg(windows)]
        for s in olcum::acilis_programlari() {
            println!("açılış: {s}");
        }
    }

    #[test]
    #[ignore]
    fn canli_disk() {
        let b = std::time::Instant::now();
        let m = disk(&std::env::var("AJAN_DISK").unwrap_or_default(), &|| false, &|d| println!("{d}"));
        println!("{m}\n-- {:?}", b.elapsed());
    }
}
