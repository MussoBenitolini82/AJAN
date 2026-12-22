//! Toplu işlerin uygulanması ve geri alınması.
//!
//! İş, ilk dosyaya dokunulmadan ÖNCE günlüğe yazılır; ortada kesilirse her dosyanın nerede olduğu
//! günlükteki `asama` ve dosyaların kendisinden bulunur. Adı bu işin başka bir dosyasıyla çakışanlar
//! (a→b, b→a ya da yalnız harf farkı) önce ara ada, sonra yerine taşınır:
//! asama 1: ara adda ya da eski yerinde; asama 2: ara adda ya da yeni yerinde.
use super::gezgin::{copa_at, ezmeden_tasi, kopyala};
use super::kaynak::{ad, Dosya};
use crate::araclar::{benzersiz_hedef_yol, kucuk_yol, yer_durumu, Yer};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Geri alınabilir iş sayısı.
const SAKLANAN: usize = 10;
const KILIT_BEKLEME: Duration = Duration::from_millis(400);

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Tur {
    /// Dosya yer ya da ad değiştirdi; geri alınca eskisine döner.
    Tasi,
    /// Yeni dosya oluştu; geri alınca Geri Dönüşüm Kutusu'na gider.
    Uret,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Adim {
    pub eski: PathBuf,
    pub yeni: PathBuf,
    #[serde(default)]
    pub ara: bool,
    /// Başka sürücüye: kopyala, doğrula, sonra kaldır.
    #[serde(default)]
    pub capraz: bool,
    /// Üretilen dosyada 0: boyutu henüz bilinmiyor.
    pub boyut: u64,
    pub degisim: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Is {
    /// Başlangıç anı (1970'ten beri milisaniye); aynı zamanda iş numarası.
    pub no: u64,
    pub ad: String,
    pub tur: Tur,
    pub bitti: bool,
    pub asama: u8,
    /// Bu iş için açılan klasörler; geri alınca boşsa kaldırılır.
    pub klasorler: Vec<PathBuf>,
    pub adimlar: Vec<Adim>,
    /// Bir kez geri alınmaya çalışıldı, kalanlar engelli.
    #[serde(default)]
    pub denendi: bool,
}

#[derive(Debug, Default)]
pub struct Rapor {
    pub tamam: usize,
    pub uyarilar: Vec<String>,
    pub durduruldu: bool,
    /// Sürücü bağlı değil, dosya açık gibi geçici engel: kayıt günlükten atılmaz.
    engel: bool,
    /// Ne eski ne yeni yerine konabilip benzersiz ada düşen adımlar.
    kayan: HashSet<usize>,
}

pub struct Ortam<'a> {
    pub gunluk: PathBuf,
    pub onayla: &'a dyn Fn(&str) -> bool,
    pub iptal: &'a dyn Fn() -> bool,
    pub durum: &'a dyn Fn(&str),
}

pub fn yol() -> Result<PathBuf, String> {
    Ok(crate::veri_klasoru_yolu().ok_or("Uygulama veri klasörü bulunamadı.")?.join("Ajan").join("toplu_gunluk.json"))
}

pub fn oku(gunluk: &Path) -> Result<Vec<Is>, String> {
    crate::dosya::json_liste(gunluk)
}

/// İşi yazar (varsa günceller); adımı kalmayan iş günlükten çıkar.
fn yaz(gunluk: &Path, is: &Is) -> Result<(), String> {
    let mut l = oku(gunluk)?;
    let yer = l.iter().position(|i| i.no == is.no);
    match yer {
        Some(i) if is.adimlar.is_empty() => drop(l.remove(i)),
        Some(i) => l[i] = is.clone(),
        None if is.adimlar.is_empty() => return Ok(()),
        None => l.push(is.clone()),
    }
    let fazla = l.len().saturating_sub(SAKLANAN);
    l.drain(..fazla);
    let b = serde_json::to_vec(&l).map_err(|e| format!("Günlük yazılamadı: {e}"))?;
    crate::dosya::atomik_yaz(gunluk, b).map_err(|e| format!("Günlük yazılamadı: {e}"))
}

/// Aynı anda tek toplu iş: iki iş birbirinin dosyasını taşımasın, süren iş geri alınmasın.
fn is_kilidi(gunluk: &Path) -> Result<File, String> {
    if let Some(u) = gunluk.parent() {
        let _ = fs::create_dir_all(u);
    }
    let f = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(gunluk.with_extension("kilit"))
        .map_err(|e| format!("Toplu iş kilidi açılamadı: {e}"))?;
    // Windows dışında o an başlatılan bir program, bırakılmış kilidi çok kısa süre tutabilir: hemen vazgeçilmez.
    let son = Instant::now() + KILIT_BEKLEME;
    while f.try_lock().is_err() {
        if Instant::now() >= son {
            return Err("Başka bir toplu iş sürüyor; bitince yeniden dene.".into());
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    Ok(f)
}

fn var(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok()
}

impl Is {
    pub fn yeni(ad: impl Into<String>, tur: Tur, adimlar: Vec<Adim>) -> Self {
        let mut is = Is { no: 0, ad: ad.into(), tur, bitti: false, asama: 1, klasorler: vec![], adimlar, denendi: false };
        is.ara_belirle();
        is
    }
    /// Yeri, bu işin başka bir dosyasının eski ya da yeni yeriyle aynı olanlar ara addan geçer.
    fn ara_belirle(&mut self) {
        let kaynaklar: HashSet<PathBuf> = self.adimlar.iter().map(|a| kucuk_yol(&a.eski)).collect();
        let hedefler: HashSet<PathBuf> = self.adimlar.iter().map(|a| kucuk_yol(&a.yeni)).collect();
        // Eskisi yenisiyle aynı olan adım geri alınmış demektir.
        for a in self.adimlar.iter_mut().filter(|a| a.eski != a.yeni) {
            a.ara = self.tur == Tur::Tasi
                && !a.capraz
                && (kaynaklar.contains(&kucuk_yol(&a.yeni)) || hedefler.contains(&kucuk_yol(&a.eski)));
        }
    }

    fn gecici(&self, klasor_dosyasi: &Path, i: usize) -> PathBuf {
        klasor_dosyasi.with_file_name(format!("~ajan-{}-{i}.tmp", self.no))
    }
    /// Ara ad eski yerin yanındadır; geri alırken de aynısı kullanılır.
    fn ara_yolu(&self, i: usize) -> PathBuf {
        self.gecici(&self.adimlar[i].eski, i)
    }
    /// Dosya şimdi nerede? İki yerde birden bir şey varsa hangisinin bizim olduğu bilinmez: `None`.
    fn konum(&self, i: usize) -> Option<PathBuf> {
        let a = &self.adimlar[i];
        if a.eski == a.yeni {
            return Some(a.eski.clone()).filter(|p| var(p));
        }
        if a.ara {
            let ara = self.ara_yolu(i);
            let p = if var(&ara) { ara } else if self.asama == 1 { a.eski.clone() } else { a.yeni.clone() };
            return Some(p).filter(|p| var(p));
        }
        match (var(&a.eski), var(&a.yeni)) {
            (true, false) => Some(a.eski.clone()),
            (false, true) => Some(a.yeni.clone()),
            _ => None,
        }
    }
    fn geri_alindi(&mut self, i: usize) {
        let a = &mut self.adimlar[i];
        a.yeni = a.eski.clone();
        a.ara = false;
    }
    /// Bir dosya hâlâ ara adında mı?
    fn arada_var(&self) -> bool {
        (0..self.adimlar.len()).any(|i| self.adimlar[i].ara && yer_durumu(&self.ara_yolu(i)) != Yer::Yok)
    }
    fn numarala(&mut self, gunluk: &Path) -> Result<(), String> {
        let simdi = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
        self.no = oku(gunluk)?.last().map_or(simdi, |s| simdi.max(s.no + 1));
        Ok(())
    }
    /// Günlük yazıldıktan sonra çağrılır.
    fn klasor_ac(&self) -> Result<(), String> {
        for k in &self.klasorler {
            if let Err(e) = fs::create_dir(k) {
                if !k.is_dir() {
                    return Err(format!("`{}` klasörü açılamadı: {e}", k.display()));
                }
            }
        }
        Ok(())
    }
    fn klasor_kaldir(&self) {
        // Yalnız boş klasör silinir.
        for k in self.klasorler.iter().rev() {
            let _ = fs::remove_dir(k);
        }
    }
}

/// Kopyalar ve kopyanın aynı olduğunu okuyarak doğrular; değişiklik tarihi korunur.
fn dogrulayarak_kopyala(kaynak: &Dosya, hedef: &Path, iptal: &dyn Fn() -> bool) -> Result<(), String> {
    let hata = |e: std::io::Error| format!("kopyalanamadı: {e}");
    kopyala(&kaynak.yol, hedef, iptal).map_err(|e| if e.kind() == std::io::ErrorKind::Interrupted { "durduruldu".into() } else { hata(e) })?;
    let (mut x, mut y) = (File::open(&kaynak.yol).map_err(hata)?, File::open(hedef).map_err(hata)?);
    let (mut p, mut q) = (vec![0u8; 1 << 20], vec![0u8; 1 << 20]);
    loop {
        if iptal() {
            return Err("durduruldu".into());
        }
        let n = x.read(&mut p).map_err(hata)?;
        if n == 0 {
            if y.read(&mut q).map_err(hata)? != 0 {
                return Err("kopya kaynakla aynı değil".into());
            }
            break;
        }
        y.read_exact(&mut q[..n]).map_err(hata)?;
        if p[..n] != q[..n] {
            return Err("kopya kaynakla aynı değil".into());
        }
    }
    if !kaynak.ayni_mi() {
        return Err("kopyalanırken değişti".into());
    }
    Ok(())
}

/// Salt okunur dosyanın kopyası da salt okunurdur; tarih yazılırken açılır.
fn tarih_yaz(yol: &Path, nano: u64) -> std::io::Result<()> {
    let izin = fs::metadata(yol)?.permissions();
    if izin.readonly() {
        let mut acik = izin.clone();
        #[allow(clippy::permissions_set_readonly_false)]
        acik.set_readonly(false);
        fs::set_permissions(yol, acik)?;
    }
    let f = fs::OpenOptions::new().write(true).open(yol)?;
    f.set_modified(UNIX_EPOCH + Duration::from_nanos(nano))?;
    f.sync_all()?;
    drop(f);
    if izin.readonly() {
        fs::set_permissions(yol, izin)?;
    }
    Ok(())
}

/// Salt okunur dosyayı da kaldırır; silme başarısız olursa eski salt-okunur iznini geri koyar.
fn kaldir(yol: &Path) -> std::io::Result<()> {
    match fs::remove_file(yol) {
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
            let eski = fs::metadata(yol)?.permissions();
            if !eski.readonly() {
                return Err(e);
            }
            let mut acik = eski.clone();
            #[allow(clippy::permissions_set_readonly_false)]
            acik.set_readonly(false);
            fs::set_permissions(yol, acik)?;
            fs::remove_file(yol).inspect_err(|_| {
                let _ = fs::set_permissions(yol, eski);
            })
        }
        r => r,
    }
}

/// Önce geçici ada üretir; hedefte yalnız tamamlanmış dosya görünür ve var olan ezilmez.
fn gecici_ile(gecici: &Path, hedef: &Path, degisim: u64, uret: &mut dyn FnMut(&Path) -> Result<bool, String>) -> Result<bool, String> {
    let mut is = || -> Result<bool, String> {
        if var(hedef) {
            return Err("yerinde başka dosya var".into());
        }
        if !uret(gecici)? {
            return Ok(false);
        }
        tarih_yaz(gecici, degisim).map_err(|e| format!("yazılamadı: {e}"))?;
        ezmeden_tasi(gecici, hedef).map_err(|e| format!("yerine konamadı: {e}"))?;
        Ok(true)
    };
    let s = is();
    if !matches!(s, Ok(true)) {
        let _ = kaldir(gecici);
    }
    s
}

/// Başka sürücüye taşıma. Kaynak ancak kopya yerine konduktan sonra kaldırılır.
fn capraz_tasi(is: &Is, i: usize, nereden: &Path, nereye: &Path, iptal: &dyn Fn() -> bool) -> Result<(), String> {
    let d = Dosya::oku(nereden).map_err(|e| format!("okunamadı: {e}"))?;
    gecici_ile(&is.gecici(nereye, i), nereye, d.degisim, &mut |g| dogrulayarak_kopyala(&d, g, iptal).map(|_| true))?;
    if let Err(e) = d.ayni_mi().then(|| kaldir(nereden)).unwrap_or(Err(std::io::ErrorKind::ResourceBusy.into())) {
        // Kaynak duruyor: iki kopya bırakmaktansa az önce doğrulanan kopya kaldırılır.
        let _ = kaldir(nereye);
        return Err(format!("eski yerinden kaldırılamadı: {e}"));
    }
    Ok(())
}

/// Üretilmiş dosya kullanıcı tarafından değiştirilmemişse `true` (FAT tarihi 2 saniyeye yuvarlar).
fn bizim_mi(a: &Adim, yol: &Path) -> bool {
    Dosya::oku(yol).is_ok_and(|d| (a.boyut == 0 || d.boyut == a.boyut) && d.degisim.abs_diff(a.degisim) <= 2_000_000_000)
}

/// Dosyaları `ileri` ise yeni, değilse eski yerlerine götürür. Tamamlanan adımların sırası döner.
/// `sakla` aşama değişince çağrılır; yazamazsa ara ada geçilmez.
fn yurut(is: &mut Is, ileri: bool, ort: &Ortam, sakla: &dyn Fn(&Is) -> Result<(), String>, r: &mut Rapor) -> HashSet<usize> {
    let hedef = |a: &Adim| if ileri { a.yeni.clone() } else { a.eski.clone() };
    let mut bitti = HashSet::new();
    let mut yer: HashMap<usize, PathBuf> = HashMap::new();
    // Bağlı olmayan sürücüdeki dosya silinmiş sayılmasın.
    let erisilmez: HashSet<usize> = (0..is.adimlar.len())
        .filter(|i| [&is.adimlar[*i].eski, &is.adimlar[*i].yeni].iter().any(|p| yer_durumu(p) == Yer::Erisilemez))
        .collect();
    for i in &erisilmez {
        r.engel = true;
        let a = &is.adimlar[*i];
        r.uyarilar.push(format!("`{}` şu an erişilemiyor.", if ileri { &a.eski } else { &a.yeni }.display()));
    }
    // Ara addakilerin yeri aşamaya bağlıdır; biri görünmüyorken aşama değiştirilmez.
    if erisilmez.iter().any(|i| is.adimlar[*i].ara) {
        return bitti;
    }
    for i in (0..is.adimlar.len()).filter(|i| !erisilmez.contains(i)) {
        let a = &is.adimlar[i];
        match is.konum(i) {
            Some(p) if p == hedef(a) => {
                bitti.insert(i);
            }
            Some(p) => {
                let degisti = ileri && !Dosya { yol: p.clone(), boyut: a.boyut, degisim: a.degisim }.ayni_mi();
                if degisti {
                    r.uyarilar.push(format!("`{}` plandan sonra değişti, atlandı.", ad(&a.eski)));
                } else {
                    yer.insert(i, p);
                }
            }
            None if !ileri && a.capraz && var(&a.eski) && var(&a.yeni) && bizim_mi(a, &a.yeni) && bizim_mi(a, &a.eski) => {
                // Kopya yerine kondu ama kaynak kaldırılmadan kesildi.
                match copa_at(&a.yeni) {
                    Ok(()) => {
                        bitti.insert(i);
                        r.tamam += 1;
                    }
                    Err(e) => {
                        r.engel |= e.gecici;
                        r.uyarilar.push(format!("`{}`: {}", a.yeni.display(), e.ne));
                    }
                }
            }
            None if var(&hedef(a)) => r.uyarilar.push(format!("`{}` yerinde başka dosya var, atlandı.", hedef(a).display())),
            None => {
                r.uyarilar.push(format!("`{}` bulunamadı.", if ileri { &a.eski } else { &a.yeni }.display()));
                if !ileri {
                    // Kullanıcı silmiş ya da taşımış: geri alınacak bir şey kalmadı.
                    bitti.insert(i);
                }
            }
        }
    }
    // Yeri, bu işte yerinden ayrılmayacak bir dosyayla dolu olan atlanır; atlanan da başkasının yerini tutar.
    loop {
        let ayrilan: HashSet<PathBuf> = yer.values().map(|p| kucuk_yol(p)).collect();
        let dolu: Vec<usize> = yer.keys().copied().filter(|i| {
            let h = hedef(&is.adimlar[*i]);
            var(&h) && !ayrilan.contains(&kucuk_yol(&h))
        }).collect();
        if dolu.is_empty() {
            break;
        }
        for i in dolu {
            r.uyarilar.push(format!("`{}` yerinde başka dosya var, atlandı.", hedef(&is.adimlar[i]).display()));
            if yer.remove(&i) == Some(is.ara_yolu(i)) && is.adimlar[i].ara {
                aradan_kurtar(is, i, ileri, r);
            }
        }
    }

    let mut sira: Vec<usize> = yer.keys().copied().collect();
    sira.sort_unstable();
    if (ort.iptal)() {
        r.durduruldu = true;
        return bitti;
    }
    let aralik: Vec<usize> = sira.iter().copied().filter(|i| is.adimlar[*i].ara).collect();
    if !aralik.is_empty() {
        // Geri dönüş yarıda kesilmişse kimi dosya zaten eski yerindedir; aşama 2 onları yeni yerinde aratırdı.
        if !ileri {
            for i in &bitti {
                is.geri_alindi(*i);
            }
        }
        let onceki = std::mem::replace(&mut is.asama, if ileri { 1 } else { 2 });
        if let Err(e) = sakla(is) {
            r.engel = true;
            r.uyarilar.push(e);
            is.asama = onceki;
            return bitti;
        }
        for i in &aralik {
            let ara = is.ara_yolu(*i);
            if yer[i] != ara {
                match ezmeden_tasi(&yer[i], &ara) {
                    Ok(()) => drop(yer.insert(*i, ara)),
                    Err(e) => {
                        r.engel = true;
                        r.uyarilar.push(format!("`{}` taşınamadı: {e}", ad(&is.adimlar[*i].eski)));
                        yer.remove(i);
                    }
                }
            }
        }
        // Ara ada geçmeyen (atlanan) dosyayı aşama yanlış yerde aratır; o, iki ucuna bakılarak bulunur.
        // Yalnız büyük/küçük harf değişiminde iki uç aynı dosyadır, ara bayrağı korunmalıdır.
        for i in 0..is.adimlar.len() {
            if !yer.contains_key(&i) && !bitti.contains(&i) && kucuk_yol(&is.adimlar[i].eski) != kucuk_yol(&is.adimlar[i].yeni) {
                is.adimlar[i].ara = false;
            }
        }
        is.asama = if ileri { 2 } else { 1 };
        if let Err(e) = sakla(is) {
            r.engel = true;
            r.uyarilar.push(e);
            for i in aralik.into_iter().filter(|i| yer.contains_key(i)) {
                aradan_kurtar(is, i, ileri, r);
            }
            return bitti;
        }
    }
    let toplam = sira.len();
    for (k, i) in sira.into_iter().enumerate() {
        let Some(simdi) = yer.get(&i).cloned() else { continue };
        let a = is.adimlar[i].clone();
        // Ara addaki dosya yarıda bırakılmaz.
        if !a.ara && (ort.iptal)() {
            r.durduruldu = true;
            continue;
        }
        if a.capraz || k % 50 == 0 {
            (ort.durum)(&format!("{}/{toplam}: {}", k + 1, ad(&a.eski)));
        }
        let h = hedef(&a);
        let s = if a.capraz { capraz_tasi(is, i, &simdi, &h, ort.iptal) } else { ezmeden_tasi(&simdi, &h).map_err(|e| format!("taşınamadı: {e}")) };
        match s {
            Ok(()) => {
                bitti.insert(i);
                r.tamam += 1;
            }
            Err(e) => {
                if a.capraz && (ort.iptal)() {
                    r.durduruldu = true;
                } else {
                    r.engel = true;
                    r.uyarilar.push(format!("`{}` {e}", ad(&a.eski)));
                }
                if a.ara {
                    aradan_kurtar(is, i, ileri, r);
                }
            }
        }
    }
    bitti
}

/// Yerine konamayan dosya ara adda kalmasın: geldiği yere, orası dolduysa yanına benzersiz adla.
fn aradan_kurtar(is: &mut Is, i: usize, ileri: bool, r: &mut Rapor) {
    let ara = is.ara_yolu(i);
    let geldigi = if ileri { is.adimlar[i].eski.clone() } else { is.adimlar[i].yeni.clone() };
    is.adimlar[i].ara = false;
    if ezmeden_tasi(&ara, &geldigi).is_ok() {
        return;
    }
    let klasor = geldigi.parent().unwrap_or(Path::new("")).to_path_buf();
    let yeni = benzersiz_hedef_yol(&klasor, ad(&geldigi), &HashSet::new());
    let son = if ezmeden_tasi(&ara, &yeni).is_ok() { yeni } else { ara };
    r.uyarilar.push(format!("`{}` şimdi `{}` adında.", ad(&geldigi), ad(&son)));
    is.adimlar[i].yeni = son;
    r.kayan.insert(i);
}

/// Taşıma ya da yeniden adlandırma. Onay alınmış, plan `is` içindedir.
pub fn tasi(mut is: Is, ort: &Ortam) -> Result<Rapor, String> {
    let _kilit = is_kilidi(&ort.gunluk)?;
    is.numarala(&ort.gunluk)?;
    yaz(&ort.gunluk, &is).map_err(|e| format!("{e} (hiçbir dosyaya dokunulmadı)"))?;
    if let Err(e) = is.klasor_ac() {
        is.klasor_kaldir();
        is.adimlar.clear();
        let _ = yaz(&ort.gunluk, &is);
        return Err(e);
    }
    let mut r = Rapor::default();
    let bitti = yurut(&mut is, true, ort, &|i| yaz(&ort.gunluk, i), &mut r);
    // Çıkarılan adımla ara ad numaraları kayar; hepsi yerine konduğu için sorun olmaz.
    is.adimlar = std::mem::take(&mut is.adimlar)
        .into_iter()
        .enumerate()
        .filter(|(i, _)| bitti.contains(i) || r.kayan.contains(i))
        .map(|(_, a)| a)
        .collect();
    bitir(is, ort, &mut r);
    Ok(r)
}

fn bitir(mut is: Is, ort: &Ortam, r: &mut Rapor) {
    is.bitti = true;
    if is.adimlar.is_empty() {
        is.klasor_kaldir();
    }
    // Yazılamazsa plan günlükte kalır; geri alma yapılmamış adımları zaten yerinde bulur.
    if let Err(e) = yaz(&ort.gunluk, &is) {
        r.uyarilar.push(e);
    }
}

/// Her adım için `uret(sıra, geçici yol)` yeni dosyayı yazar; `Ok(false)` gerek yok demektir.
pub fn uret(mut is: Is, ort: &Ortam, uret: &mut dyn FnMut(usize, &Path) -> Result<bool, String>) -> Result<Rapor, String> {
    let _kilit = is_kilidi(&ort.gunluk)?;
    is.numarala(&ort.gunluk)?;
    yaz(&ort.gunluk, &is).map_err(|e| format!("{e} (hiçbir dosya oluşturulmadı)"))?;
    let mut r = Rapor::default();
    let mut olan = vec![];
    if let Err(e) = is.klasor_ac() {
        is.klasor_kaldir();
        is.adimlar.clear();
        let _ = yaz(&ort.gunluk, &is);
        return Err(e);
    }
    for (i, a) in is.adimlar.iter().enumerate() {
        if (ort.iptal)() {
            r.durduruldu = true;
            break;
        }
        (ort.durum)(&format!("{}/{}: {}", i + 1, is.adimlar.len(), ad(&a.yeni)));
        match gecici_ile(&is.gecici(&a.yeni, i), &a.yeni, a.degisim, &mut |g| uret(i, g)) {
            Ok(true) => {
                let boyut = fs::metadata(&a.yeni).map_or(0, |m| m.len());
                olan.push(Adim { boyut, ..a.clone() });
            }
            Ok(false) => {}
            Err(_) if (ort.iptal)() => {
                r.durduruldu = true;
                break;
            }
            Err(e) => r.uyarilar.push(format!("`{}` {e}", ad(if a.eski.as_os_str().is_empty() { &a.yeni } else { &a.eski }))),
        }
    }
    r.tamam = olan.len();
    is.adimlar = olan;
    bitir(is, ort, &mut r);
    Ok(r)
}

/// Dosyayı doğrulayarak kopyalayan üretici.
pub fn kopya_uret<'a>(dosyalar: &'a [Dosya], iptal: &'a dyn Fn() -> bool) -> impl FnMut(usize, &Path) -> Result<bool, String> + 'a {
    |i, g| {
        if !dosyalar[i].ayni_mi() {
            return Err("plandan sonra değişti, atlandı.".into());
        }
        dogrulayarak_kopyala(&dosyalar[i], g, iptal).map(|_| true)
    }
}

pub fn yarim_var_mi(gunluk: &Path) -> bool {
    oku(gunluk).is_ok_and(|l| l.iter().any(|i| !i.bitti))
}

/// En son işi geri alır; geri alınamayan dosyalar günlükte kalır.
pub fn geri_al(ort: &Ortam) -> Result<String, String> {
    let _kilit = is_kilidi(&ort.gunluk)?;
    let Some(mut is) = oku(&ort.gunluk)?.pop() else { return Err("Geri alınacak toplu iş yok.".into()) };
    let n = is.adimlar.len();
    let ne = match is.tur {
        Tur::Tasi => format!("{n} dosya eski yerine ve adına dönecek."),
        Tur::Uret => format!("Oluşturulan {n} dosya Geri Dönüşüm Kutusu'na taşınacak."),
    };
    let ornek: Vec<String> = is.adimlar.iter().take(10).map(|a| match is.tur {
        Tur::Tasi => format!("{} -> {}", a.yeni.display(), a.eski.display()),
        Tur::Uret => a.yeni.display().to_string(),
    }).collect();
    let fazla = if n > 10 { format!("\n… ve {} dosya daha", n - 10) } else { String::new() };
    let yarim = if is.bitti { "" } else { " (yarım kalmıştı)" };
    if !(ort.onayla)(&format!("Son toplu iş geri alınacak: {}{yarim}\n{ne}\n\n{}{fazla}", is.ad, ornek.join("\n"))) {
        return Ok("Tamam, geri almadım.".into());
    }

    let mut r = Rapor::default();
    // Yarım kalan işten artan geçici kopya. Adı bu işe özeldir; taşınan dosyanın kendisi olan ara ad değildir.
    for i in 0..n {
        let a = &is.adimlar[i];
        if is.tur == Tur::Uret || a.capraz {
            let _ = kaldir(&is.gecici(&a.yeni, i));
            if a.capraz {
                let _ = kaldir(&is.gecici(&a.eski, i));
            }
        }
    }
    let bitti = match is.tur {
        Tur::Tasi => yurut(&mut is, false, ort, &|i| yaz(&ort.gunluk, i), &mut r),
        Tur::Uret => {
            let mut b = HashSet::new();
            for (i, a) in is.adimlar.iter().enumerate() {
                if (ort.iptal)() {
                    r.durduruldu = true;
                    break;
                }
                let yer = yer_durumu(&a.yeni);
                if yer == Yer::Yok {
                    b.insert(i);
                } else if yer == Yer::Erisilemez {
                    r.engel = true;
                    r.uyarilar.push(format!("`{}` şu an erişilemiyor.", a.yeni.display()));
                } else if !bizim_mi(a, &a.yeni) {
                    r.uyarilar.push(format!("`{}` sonradan değişmiş, yerinde bıraktım.", a.yeni.display()));
                } else if let Err(e) = copa_at(&a.yeni) {
                    r.engel |= e.gecici;
                    r.uyarilar.push(format!("`{}`: {}", a.yeni.display(), e.ne));
                } else {
                    r.tamam += 1;
                    b.insert(i);
                }
            }
            b
        }
    };
    let ilerledi = !bitti.is_empty();
    // Ara ad adımın sırasından bulunur, yeri aşamadan: ara adda dosya varken ikisi de değişmez.
    let arada = is.arada_var();
    if !arada {
        is.adimlar = std::mem::take(&mut is.adimlar).into_iter().enumerate().filter(|(i, _)| !bitti.contains(i)).map(|(_, a)| a).collect();
    }
    let mut son = "";
    if arada {
        son = "\nGeri alma yarım kaldı; bitirmek için yeniden `/toplu geri` yaz.";
    } else if is.adimlar.is_empty() || (is.denendi && !ilerledi && !r.durduruldu && !r.engel) {
        if !is.adimlar.is_empty() {
            son = "\nBu dosyalar olduğu gibi kaldı; iş geri alma listesinden çıkarıldı.";
        }
        is.klasor_kaldir();
        is.adimlar.clear();
    } else {
        // Kalanların hepsi yeni yerinde duruyor.
        is.denendi = !r.durduruldu && !r.engel;
        is.asama = 2;
        is.ara_belirle();
        son = "\nKalanlar için engeli kaldırıp yeniden `/toplu geri` yazabilirsin.";
    }
    yaz(&ort.gunluk, &is)?;
    let ne = if is.tur == Tur::Tasi { "eski yerine döndü" } else { "Geri Dönüşüm Kutusu'na taşındı" };
    Ok(format!("{} dosya {ne}.{}{son}", r.tamam, r.ek()))
}

impl Rapor {
    /// Uyarılar ve durdurma bilgisi, sonuç metninin sonuna.
    pub fn ek(&self) -> String {
        let mut s = String::new();
        if self.durduruldu {
            s.push_str(" İstediğin için durdum.");
        }
        for u in self.uyarilar.iter().take(10) {
            s.push_str(&format!("\n- {u}"));
        }
        if self.uyarilar.len() > 10 {
            s.push_str(&format!("\n- … ve {} uyarı daha", self.uyarilar.len() - 10));
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::super::kaynak::testler::{adlar, Alan};
    use super::*;
    use std::cell::Cell;

    pub fn ortam<'a>(a: &Alan, iptal: &'a dyn Fn() -> bool) -> Ortam<'a> {
        Ortam { gunluk: a.0.join("g/toplu.json"), onayla: &|_| true, iptal, durum: &|_| {} }
    }
    fn is(a: &Alan, c: &[(&str, &str)]) -> Is {
        Is::yeni("deneme", Tur::Tasi, c.iter().map(|(e, y)| {
            let d = Dosya::oku(&a.0.join(e)).unwrap();
            Adim { eski: d.yol, yeni: a.0.join(y), ara: false, capraz: false, boyut: d.boyut, degisim: d.degisim }
        }).collect())
    }

    #[test]
    fn takas_zincir_ve_harf_farki_gidip_gelir() {
        let a = Alan::yeni("takas");
        for x in ["a", "b", "c", "d", "Harf"] {
            a.yaz(x, x);
        }
        let o = ortam(&a, &|| false);
        // a<->b takas, c->d->e zincir, yalnız harf farkı
        let r = tasi(is(&a, &[("a", "b"), ("b", "a"), ("c", "d"), ("d", "e"), ("Harf", "HARF")]), &o).unwrap();
        assert_eq!((r.tamam, r.uyarilar.len()), (5, 0), "{r:?}");
        assert_eq!([a.oku("a"), a.oku("b"), a.oku("d"), a.oku("e")], ["b", "a", "c", "d"]);
        assert_eq!(adlar(&a.0), ["HARF", "a", "b", "d", "e", "g"]);
        assert!(geri_al(&o).unwrap().starts_with("5 dosya"));
        assert_eq!([a.oku("a"), a.oku("b"), a.oku("c"), a.oku("d")], ["a", "b", "c", "d"]);
        assert_eq!(adlar(&a.0), ["Harf", "a", "b", "c", "d", "g"]);
        assert!(geri_al(&o).is_err());
    }

    #[test]
    fn dolu_yer_ve_degisen_dosya_atlanir() {
        let a = Alan::yeni("dolu");
        for x in ["a", "b", "c"] {
            a.yaz(x, x);
        }
        let o = ortam(&a, &|| false);
        let i = is(&a, &[("a", "x"), ("b", "a"), ("c", "y")]);
        a.yaz("x", "başkası");
        a.yaz("c", "yeni içerik");
        // a yerinden kalkamayınca b de onun yerine geçemez.
        let r = tasi(i, &o).unwrap();
        assert_eq!((r.tamam, r.uyarilar.len()), (0, 3), "{r:?}");
        assert_eq!([a.oku("a"), a.oku("b"), a.oku("c"), a.oku("x")], ["a", "b", "yeni içerik", "başkası"]);
        assert!(oku(&o.gunluk).unwrap().is_empty());
    }

    #[test]
    fn geri_alirken_dolu_yer_ezilmez() {
        let a = Alan::yeni("geridolu");
        a.yaz("a", "a");
        a.yaz("b", "b");
        let o = ortam(&a, &|| false);
        tasi(is(&a, &[("a", "k/a"), ("b", "k/b")]), &o).unwrap_or_default();
        // Klasör yoksa hiçbiri taşınmaz.
        assert_eq!(a.oku("a"), "a");
        let mut i = is(&a, &[("a", "k/a"), ("b", "k/b")]);
        i.klasorler = vec![a.0.join("k")];
        assert_eq!(tasi(i, &o).unwrap().tamam, 2);
        a.yaz("a", "yabancı");
        let m = geri_al(&o).unwrap();
        assert!(m.starts_with("1 dosya") && m.contains("başka dosya var"), "{m}");
        assert_eq!([a.oku("a"), a.oku("k/a"), a.oku("b")], ["yabancı", "a", "b"]);
        // Engel kalkınca kalan da döner, açılan klasör kaldırılır.
        fs::remove_file(a.0.join("a")).unwrap();
        assert!(geri_al(&o).unwrap().starts_with("1 dosya"));
        assert_eq!(adlar(&a.0), ["a", "b", "g"]);
    }

    /// Her günlük yazımından sonra ve her taşımadan sonra kesilmiş gibi yapılıp geri alınır.
    #[test]
    fn yarida_kesilen_is_geri_alinir() {
        // (ara ada geçen sayısı, aşama, yerine konan sayısı)
        for (gecen, asama, konan) in [(0, 1, 0), (1, 1, 0), (3, 1, 0), (3, 2, 0), (3, 2, 1), (3, 2, 3)] {
            let a = Alan::yeni(&format!("yarim{gecen}{asama}{konan}"));
            for x in ["a", "b", "c"] {
                a.yaz(x, x);
            }
            let o = ortam(&a, &|| false);
            let mut i = is(&a, &[("a", "b"), ("b", "c"), ("c", "a")]);
            i.numarala(&o.gunluk).unwrap();
            i.asama = asama;
            yaz(&o.gunluk, &i).unwrap();
            for k in 0..gecen {
                ezmeden_tasi(&i.adimlar[k].eski, &i.ara_yolu(k)).unwrap();
            }
            for k in 0..konan {
                ezmeden_tasi(&i.ara_yolu(k), &i.adimlar[k].yeni).unwrap();
            }
            assert!(yarim_var_mi(&o.gunluk));
            geri_al(&o).unwrap();
            assert_eq!([a.oku("a"), a.oku("b"), a.oku("c")], ["a", "b", "c"], "{gecen} {asama} {konan}");
            assert_eq!(adlar(&a.0), ["a", "b", "c", "g"]);
            assert!(oku(&o.gunluk).unwrap().is_empty());
        }
    }

    /// (ara ada geçen sayısı, aşama, yerine konan sayısı) kadarı yapılmış a→b→c→a dönüşü.
    fn kesik_dongu(a: &Alan, o: &Ortam, (gecen, asama, konan): (usize, u8, usize)) -> Is {
        for x in ["a", "b", "c"] {
            a.yaz(x, x);
        }
        let mut i = is(a, &[("a", "b"), ("b", "c"), ("c", "a")]);
        i.numarala(&o.gunluk).unwrap();
        i.asama = asama;
        yaz(&o.gunluk, &i).unwrap();
        (0..gecen).for_each(|k| ezmeden_tasi(&i.adimlar[k].eski, &i.ara_yolu(k)).unwrap());
        (0..konan).for_each(|k| ezmeden_tasi(&i.ara_yolu(k), &i.adimlar[k].yeni).unwrap());
        i
    }
    const KESIKLER: [(usize, u8, usize); 7] = [(0, 1, 0), (1, 1, 0), (2, 1, 0), (3, 1, 0), (3, 2, 0), (3, 2, 1), (3, 2, 3)];

    #[test]
    fn durdurulan_geri_alma_ara_adi_unutmaz() {
        for k in KESIKLER {
            let a = Alan::yeni(&format!("durdur{k:?}"));
            let dur = Cell::new(true);
            let iptal = || dur.get();
            let o = ortam(&a, &iptal);
            kesik_dongu(&a, &o, k);
            for _ in 0..2 {
                let _ = geri_al(&o);
            }
            dur.set(false);
            // Hepsi zaten eski yerindeyse iş ilk denemede kapanmıştır.
            let _ = geri_al(&o);
            assert_eq!([a.oku("a"), a.oku("b"), a.oku("c")], ["a", "b", "c"], "{k:?}");
            assert_eq!(adlar(&a.0), ["a", "b", "c", "g"]);
            assert!(oku(&o.gunluk).unwrap().is_empty());
        }
    }

    /// Geri alma da günlük yazımından hemen sonra kesilebilir ya da günlük yazılamayabilir.
    #[test]
    fn kesilen_geri_alma_yeniden_baslar() {
        for k in KESIKLER {
            for (kacinci, coker) in [(1, true), (2, true), (1, false), (2, false)] {
                let a = Alan::yeni(&format!("cift{k:?}{kacinci}{coker}"));
                let o = ortam(&a, &|| false);
                let mut i = kesik_dongu(&a, &o, k);
                let n = Cell::new(0);
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    yurut(&mut i, false, &o, &|i| {
                        n.set(n.get() + 1);
                        if n.get() == kacinci && !coker {
                            return Err("disk dolu".into());
                        }
                        yaz(&o.gunluk, i)?;
                        assert!(n.get() != kacinci, "süreç kesildi");
                        Ok(())
                    }, &mut Rapor::default())
                }));
                if n.get() >= kacinci && !coker {
                    // Yazılamadan dönen iş günlüğü geri_al'daki gibi sonradan güncellenir.
                    yaz(&o.gunluk, &i).unwrap();
                }
                for _ in 0..3 {
                    let _ = geri_al(&o);
                }
                assert_eq!([a.oku("a"), a.oku("b"), a.oku("c")], ["a", "b", "c"], "{k:?} {kacinci} {coker}");
                assert_eq!(adlar(&a.0), ["a", "b", "c", "g"]);
            }
        }
    }

    #[test]
    #[cfg(windows)]
    fn bagli_olmayan_surucudeki_kayit_kalir() {
        let a = Alan::yeni("surucu");
        let yok = crate::araclar::bos_surucu();
        for tur in [Tur::Tasi, Tur::Uret] {
            for (eski, yeni) in [(a.0.join("a"), yok.join("a")), (yok.join("k\\a"), a.yaz("a2", "x"))] {
                if tur == Tur::Uret && !yeni.starts_with(&yok) {
                    continue;
                }
                let o = ortam(&a, &|| false);
                let mut i = Is::yeni("x", tur, vec![Adim { eski, yeni, ara: false, capraz: true, boyut: 1, degisim: 1 }]);
                i.numarala(&o.gunluk).unwrap();
                i.bitti = true;
                yaz(&o.gunluk, &i).unwrap();
                for _ in 0..3 {
                    let m = geri_al(&o).unwrap();
                    assert!(m.starts_with("0 dosya") && m.contains("erişilemiyor"), "{m}");
                    assert_eq!(oku(&o.gunluk).unwrap()[0].adimlar, i.adimlar);
                }
                assert!(yeni_var_mi(&i, &yok));
                fs::remove_file(&o.gunluk).unwrap();
            }
        }
        // Gerçekten silinen (klasörüyle birlikte de olsa) günlükten çıkar.
        a.yaz("a", "a");
        a.yaz("b", "b");
        let o = ortam(&a, &|| false);
        let mut i = is(&a, &[("a", "k/a"), ("b", "k/b")]);
        i.klasorler = vec![a.0.join("k")];
        tasi(i, &o).unwrap();
        fs::remove_dir_all(a.0.join("k")).unwrap();
        assert!(geri_al(&o).unwrap().contains("bulunamadı"));
        assert!(oku(&o.gunluk).unwrap().is_empty());
    }
    #[cfg(windows)]
    fn yeni_var_mi(i: &Is, yok: &Path) -> bool {
        i.adimlar[0].yeni.starts_with(yok) || var(&i.adimlar[0].yeni)
    }

    /// Açık tutulan dosya taşınamaz; kapanınca geri alma sürer.
    #[test]
    #[cfg(windows)]
    fn acik_dosya_ikinci_denemede_de_kayitta_kalir() {
        use std::os::windows::fs::OpenOptionsExt;
        let a = Alan::yeni("acik");
        a.yaz("a", "a");
        let o = ortam(&a, &|| false);
        tasi(is(&a, &[("a", "b")]), &o).unwrap();
        let f = fs::OpenOptions::new().read(true).share_mode(1).open(a.0.join("b")).unwrap();
        for _ in 0..3 {
            assert!(geri_al(&o).unwrap().starts_with("0 dosya"));
        }
        drop(f);
        assert!(geri_al(&o).unwrap().starts_with("1 dosya"));
        assert_eq!(adlar(&a.0), ["a", "g"]);
    }

    #[test]
    fn capraz_tasima_dogrular_ve_yarim_kopya_temizlenir() {
        let a = Alan::yeni("capraz");
        a.yaz("a", "aaa");
        a.yaz("b", "bbb");
        let o = ortam(&a, &|| false);
        let mut i = is(&a, &[("a", "k/a"), ("b", "k/b")]);
        i.klasorler = vec![a.0.join("k")];
        i.adimlar.iter_mut().for_each(|x| x.capraz = true);
        let tarih = i.adimlar[0].degisim;
        assert_eq!(tasi(i, &o).unwrap().tamam, 2);
        assert_eq!((adlar(&a.0), adlar(&a.0.join("k"))), (vec!["g".into(), "k".into()], vec!["a".into(), "b".into()]));
        assert_eq!(Dosya::oku(&a.0.join("k/a")).unwrap().degisim, tarih);
        geri_al(&o).unwrap();
        assert_eq!(adlar(&a.0), ["a", "b", "g"]);

        // Kopya yerine konmuş, kaynak daha kaldırılmamış; ikincinin geçici kopyası yarım.
        let mut i = is(&a, &[("a", "k/a"), ("b", "k/b")]);
        i.klasorler = vec![a.0.join("k")];
        i.adimlar.iter_mut().for_each(|x| x.capraz = true);
        i.numarala(&o.gunluk).unwrap();
        yaz(&o.gunluk, &i).unwrap();
        i.klasor_ac().unwrap();
        fs::copy(a.0.join("a"), a.0.join("k/a")).unwrap();
        tarih_yaz(&a.0.join("k/a"), i.adimlar[0].degisim).unwrap();
        fs::write(i.gecici(&a.0.join("k/b"), 1), "b").unwrap();
        geri_al(&o).unwrap();
        assert_eq!((adlar(&a.0), a.oku("a"), a.oku("b")), (vec!["a".into(), "b".into(), "g".into()], "aaa".into(), "bbb".into()));
    }

    #[test]
    fn iptal_ve_uretilenin_geri_alinmasi() {
        let a = Alan::yeni("uret");
        let d: Vec<Dosya> = ["a", "b", "c"].iter().map(|x| Dosya::oku(&a.yaz(x, x)).unwrap()).collect();
        let sayac = Cell::new(0);
        let iptal = || {
            sayac.set(sayac.get() + 1);
            sayac.get() > 6
        };
        let o = ortam(&a, &iptal);
        let adim = |d: &Dosya| Adim { eski: d.yol.clone(), yeni: a.0.join("k").join(d.ad()), ara: false, capraz: false, boyut: 0, degisim: d.degisim };
        let mut i = Is::yeni("kopya", Tur::Uret, d.iter().map(adim).collect());
        i.klasorler = vec![a.0.join("k")];
        let r = uret(i, &o, &mut kopya_uret(&d, &iptal)).unwrap();
        assert!(r.durduruldu && r.tamam > 0 && r.tamam < 3, "{r:?}");
        assert_eq!(adlar(&a.0.join("k")).len(), r.tamam, "yarım dosya kalmamalı");
        // Kullanıcının değiştirdiği kopya silinmez.
        a.yaz("k/a", "düzenledim");
        let o = ortam(&a, &|| false);
        let m = geri_al(&o).unwrap();
        assert!(m.contains("sonradan değişmiş"), "{m}");
        assert_eq!(adlar(&a.0.join("k")), ["a"]);
        // İkinci denemede de engelliyse iş listeden çıkar; daha eski işe sıra gelir.
        assert!(geri_al(&o).unwrap().contains("listesinden çıkarıldı"));
        assert_eq!((a.oku("k/a"), a.oku("a")), ("düzenledim".into(), "a".into()));
    }

    #[test]
    fn suren_is_varken_ikincisi_baslamaz() {
        let a = Alan::yeni("kilit");
        a.yaz("a", "a");
        let o = ortam(&a, &|| false);
        let k = is_kilidi(&o.gunluk).unwrap();
        assert!(tasi(is(&a, &[("a", "b")]), &o).unwrap_err().contains("sürüyor"));
        assert!(geri_al(&o).unwrap_err().contains("sürüyor"));
        drop(k);
        assert_eq!(tasi(is(&a, &[("a", "b")]), &o).unwrap().tamam, 1);
    }

    #[test]
    fn salt_okunur_gecici_dosya_temizlenir() {
        let a = Alan::yeni("saltokunur");
        let gec = a.0.join("~ajan-1-0.tmp");
        let hedef = a.0.join("hedef");
        let sonuc = gecici_ile(&gec, &hedef, 1_700_000_000_000_000_000, &mut |g| {
            fs::write(g, "veri").unwrap();
            let mut izin = fs::metadata(g).unwrap().permissions();
            izin.set_readonly(true);
            fs::set_permissions(g, izin).unwrap();
            Err("iptal".into())
        });
        assert!(sonuc.is_err());
        assert!(!gec.exists(), "salt okunur gecici dosya silinmeli");
    }
}
