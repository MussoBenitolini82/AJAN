//! `/ciz <tarif>`: soylenen olculerle SolidWorks'te parca cizer.
//!
//! Tarif sabit, kucuk bir semaya cevrilir (`tarif`), kodda dogrulanir (`parca`), kullanici ozeti
//! onaylarsa SolidWorks COM'dan surulur (`cizim`); olculer modelsiz cozulduyse onay sorulmaz.
//! Modelden kod ya da makro calistirilmaz. Cizim her zaman yeni belgededir, istenmeden kaydedilmez,
//! kullanicinin belgelerine dokunulmaz. Son cizim hatirlanir: "ortasına 8'lik delik aç", "geri al",
//! "STL olarak kaydet" (`duzenle`) onu bastan yeni belgede cizer ya da kaydeder.
//! "ön düzlemde sketch aç" gibi temel adimlar (`adim`) kullanicinin acik belgesinde yapilir; yalniz istenen adim.

mod adim;
#[cfg(windows)]
mod cizim;
#[cfg(windows)]
mod com;
mod duzenle;
mod parca;
mod tarif;

use adim::Adim;
use duzenle::{Niyet, Tur};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use parca::{beklenen, dogrula, ozet, s, Beklenen, Parca};

const IPTAL: &str = "Çizim iptal edildi.";
const ACIK_DEGIL: &str = "Son çizdiğim parça SolidWorks'te artık açık değil ya da adı değişmiş; kaydetmedim.";

const HANGI_DUZLEM: &str = "Hangi düzlemde açayım? Ön, üst ya da sağ de; ya da bir düzlem veya düz yüzey seçip yeniden söyle.";
/// "Hangi düzlemde?" sorusunun cevap suresi.
const SORU_SURE: Duration = Duration::from_secs(60);
/// Bu kadar sure sonra "delikleri 10 yap" gibi cumleler artik son cizime baglanmaz (`/ciz ...` her zaman baglanir).
const CUMLE_SURE: Duration = Duration::from_secs(3600);
/// Tek basina "geri al"in son cizimi anlattigi sure.
const GERI_SURE: Duration = Duration::from_secs(300);
/// Ajan kapanip acilsa da son cizim bu kadar gun hatirlanir.
const HATIRLA: Duration = Duration::from_secs(30 * 24 * 3600);
const EN_COK_ADIM: usize = 50;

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
    kimlik: Kimlik,
    /// Yerine gecilen belge kapatildi mi; None: yerine gecilen belge yok.
    eski_kapandi: Option<bool>,
}

/// Cizdigimiz belge. Ad, yol ve surec tutmuyorsa artik bizim degildir.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
struct Kimlik {
    surec: i64,
    baslik: String,
    /// Kaydedilmediyse bos.
    yol: String,
    /// Cizim bitince alinan icerik izi; None: alinamadi, belge hic kapatilmaz.
    imza: Option<String>,
}

/// SolidWorks'e giden kisim; testlerde sahtesi var.
trait Surucu {
    /// Yeni belgede cizer; cizim tuttuysa dokunulmamis `eski` belgeyi kapatir.
    fn cizdir(&self, p: &Parca, eski: Option<&Kimlik>, iptal: &dyn Fn() -> bool, durum: &dyn Fn(&str)) -> Result<Sonuc, String>;
    /// Dokunulmamissa kapatir; emin olunamazsa false.
    fn kapat(&self, k: &Kimlik, iptal: &dyn Fn() -> bool) -> Result<bool, String>;
    fn kaydet(&self, k: &Kimlik, yol: &Path, iptal: &dyn Fn() -> bool) -> Result<Kimlik, String>;
    /// Kullanicinin etkin belgesinde tek adim; kaydetmez, kapatmaz.
    fn adim(&self, a: Adim, iptal: &dyn Fn() -> bool, durum: &dyn Fn(&str)) -> Result<String, String>;
}

#[cfg(not(windows))]
struct SolidWorks;

#[cfg(not(windows))]
impl Surucu for SolidWorks {
    fn cizdir(&self, _: &Parca, _: Option<&Kimlik>, _: &dyn Fn() -> bool, _: &dyn Fn(&str)) -> Result<Sonuc, String> {
        Err("SolidWorks yalnız Windows'ta çalışır.".into())
    }
    fn kapat(&self, _: &Kimlik, _: &dyn Fn() -> bool) -> Result<bool, String> {
        Ok(false)
    }
    fn kaydet(&self, _: &Kimlik, _: &Path, _: &dyn Fn() -> bool) -> Result<Kimlik, String> {
        Err("SolidWorks yalnız Windows'ta çalışır.".into())
    }
    fn adim(&self, _: Adim, _: &dyn Fn() -> bool, _: &dyn Fn(&str)) -> Result<String, String> {
        Err("SolidWorks yalnız Windows'ta çalışır.".into())
    }
}

/// Son cizim ve onceki halleri; dosyada da durur (`Kayit`).
struct Hafiza {
    adimlar: Vec<Parca>,
    belge: Kimlik,
    an: Option<Instant>,
    /// Ajan'in son isi cizim mi.
    son_is: bool,
    /// "Hangi düzlemde?" sorusunun ani.
    soru: Option<Instant>,
}

static HAFIZA: Mutex<Hafiza> = Mutex::new(Hafiza::bos());

/// Hafizanin dosyadaki hali.
#[derive(serde::Serialize, serde::Deserialize)]
struct Kayit {
    /// Son cizimin zamani (UNIX sn).
    zaman: u64,
    adimlar: Vec<Parca>,
    belge: Kimlik,
}

fn kayit_yolu() -> Option<PathBuf> {
    crate::veri_klasoru_yolu().map(|d| d.join("Ajan").join("son_cizim.json"))
}

fn simdi() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Program acilinca bir kez dosyadan okunur; bozuk ya da eski kayit yok sayilir.
fn hafiza() -> &'static Mutex<Hafiza> {
    static OKUNDU: std::sync::Once = std::sync::Once::new();
    OKUNDU.call_once(|| {
        if let Some(h) = kayit_yolu().and_then(|y| std::fs::read_to_string(y).ok()).and_then(|m| Hafiza::oku(&m, simdi())) {
            *kilit(&HAFIZA) = h;
        }
    });
    &HAFIZA
}

fn kilit(h: &Mutex<Hafiza>) -> MutexGuard<'_, Hafiza> {
    h.lock().unwrap_or_else(|x| x.into_inner())
}

impl Hafiza {
    const fn bos() -> Self {
        Self { adimlar: vec![], belge: Kimlik { surec: 0, baslik: String::new(), yol: String::new(), imza: None }, an: None, son_is: false, soru: None }
    }

    /// Yuklenen cizimin `an`i yoktur: yalniz cizimi acikca anan cumleler ona baglanir.
    fn oku(metin: &str, simdi: u64) -> Option<Self> {
        let k: Kayit = serde_json::from_str(metin).ok()?;
        let taze = simdi.saturating_sub(k.zaman) < HATIRLA.as_secs() && k.adimlar.len() <= EN_COK_ADIM;
        (taze && k.adimlar.iter().all(|p| dogrula(p).is_ok())).then(|| Self { adimlar: k.adimlar, belge: k.belge, an: None, son_is: false, soru: None })
    }

    fn yaz(&self, zaman: u64) -> Option<String> {
        serde_json::to_string(&Kayit { zaman, adimlar: self.adimlar.clone(), belge: self.belge.clone() }).ok()
    }

    /// Cumle acikca son cizimle mi ilgili?
    fn tanir(&self, metin: &str) -> bool {
        let Some(son) = self.adimlar.last() else { return false };
        let gecen = self.an.map_or(HATIRLA, |a| a.elapsed());
        (gecen < CUMLE_SURE || acik_cizim(metin))
            && match duzenle::niyet(metin) {
                Some(Niyet::Geri { acik }) => acik || self.son_is && gecen < GERI_SURE,
                // "cizimi kaydet" baska programdaki isi de anlatabilir.
                Some(Niyet::Kaydet(duzenle::Tur::Parca)) => self.son_is && gecen < GERI_SURE,
                Some(Niyet::Kaydet(_)) => true,
                // Araya baska is girdiyse olcu cumlesi baska bir sekil icin olabilir.
                None => (self.son_is || cizim_sozu(metin)) && duzenle::uygula(metin, son).is_some(),
            }
    }

    /// Az once "Hangi düzlemde?" soruldu ve bu cevabiysa komutu.
    fn duzlem_cevabi(&self, metin: &str) -> Option<String> {
        self.soru.filter(|s| s.elapsed() < SORU_SURE)?;
        adim::yalin_duzlem(metin).map(|d| format!("/ciz {} düzlemde sketch aç", d.ad()))
    }

    fn isle(&mut self, belge: Kimlik) {
        (self.belge, self.an, self.son_is) = (belge, Some(Instant::now()), true);
    }
}

/// Son cizime yapilan duzenleme, geri alma, kaydetme ya da SolidWorks'te temel bir adim cumlesiyse komutu.
pub fn cumle(metin: &str) -> Option<String> {
    let (son_cizim, cevap) = {
        let h = kilit(hafiza());
        (h.tanir(metin), h.duzlem_cevabi(metin))
    };
    cevap.or_else(|| (son_cizim || adim::uyar(metin, adim::Ortam::oku)).then(|| format!("/ciz {metin}")))
}

/// `/ciz` degeri parca tarifi degil, SolidWorks'te temel bir adim mi?
pub fn adim_mi(tarif: &str) -> bool {
    adim::coz(tarif).is_some()
}

/// Ajan'a yeni bir is geldi: tek basina "geri al" artik cizimi anlatmaz. Cizim bitince yeniden anlatir.
pub fn is_basladi() {
    let mut h = kilit(hafiza());
    (h.son_is, h.soru) = (false, None);
}

fn cizim_sozu(metin: &str) -> bool {
    sozu_var(metin, &["stl", "step"]) || acik_cizim(metin)
}

/// Eski cizime baglanmak icin dosya bicimi yetmez: "STL olarak kaydet" baska programda da soylenir.
fn acik_cizim(metin: &str) -> bool {
    sozu_var(metin, &["ciz", "parca", "plaka", "silindir", "delik", "delig", "cep", "pah", "solid"])
}

fn sozu_var(metin: &str, soz: &[&str]) -> bool {
    guvenlik::fold(metin).split(|c: char| !c.is_alphanumeric()).any(|k| soz.iter().any(|s| k.starts_with(s)))
}

/// Modelin sectigi `/ciz` degeri istekten mi geliyor: sayilari orada, geri alma, kaydetme ve adim acikca cizim icin.
pub fn sayilari_istekte(tarif: &str, istek: &str) -> bool {
    if adim_mi(tarif) {
        return guvenlik::fold(istek).split(|c: char| !c.is_alphanumeric()).any(|k| {
            // "solid state disk", "planet", "SketchUp" cizim adimi istemez.
            matches!(k, "sketch" | "plane") || ["solidworks", "eskiz", "duzlem"].iter().any(|s| k.starts_with(s))
        }) || adim::Ortam::oku().onde;
    }
    // Sayisiz duzenleme ("delikleri kaldır") istekte cizim gecmiyorsa modelin uydurmasi olabilir.
    let acik = duzenle::niyet(tarif).is_none() && !tarif::tek_tek(tarif).is_empty();
    tarif::sayilari_gecer(tarif, istek) && (acik || cizim_sozu(istek))
}

/// `sor`: aracsiz dil modeli; `onayla`: ozete evet/hayir; `durum`: ilerleme satiri.
pub fn ciz(
    tarif: &str,
    sor: &dyn Fn(&str) -> Result<String, String>,
    onayla: &dyn Fn(&str) -> bool,
    iptal: &dyn Fn() -> bool,
    durum: &dyn Fn(&str),
) -> Result<String, String> {
    #[cfg(windows)]
    let s = cizim::SolidWorks;
    #[cfg(not(windows))]
    let s = SolidWorks;
    if let Some((a, _)) = adim::coz(tarif) {
        return adim_ile(hafiza(), &s, a, iptal, durum);
    }
    let r = ciz_ile(hafiza(), &s, tarif, sor, onayla, iptal, durum);
    // Yazilamazsa cizim yine gecerlidir; yalniz yeniden acilista hatirlanmaz.
    let metin = kilit(hafiza()).yaz(simdi());
    if let (Some(y), Some(m)) = (kayit_yolu(), metin) {
        let _ = y.parent().map(std::fs::create_dir_all);
        let _ = crate::dosya::atomik_yaz(&y, m);
    }
    r
}

fn adim_ile(hafiza: &Mutex<Hafiza>, s: &dyn Surucu, a: Adim, iptal: &dyn Fn() -> bool, durum: &dyn Fn(&str)) -> Result<String, String> {
    let r = s.adim(a, iptal, durum);
    if r.as_ref().is_err_and(|x| x == HANGI_DUZLEM) {
        kilit(hafiza).soru = Some(Instant::now());
    }
    r
}

fn ciz_ile(
    hafiza: &Mutex<Hafiza>,
    s: &dyn Surucu,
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
    let (son, belge) = {
        let h = kilit(hafiza);
        (h.adimlar.last().cloned(), h.belge.clone())
    };
    match duzenle::niyet(tarif) {
        Some(Niyet::Geri { .. }) => return geri_al(hafiza, s, iptal, durum),
        Some(Niyet::Kaydet(tur)) => {
            let p = son.ok_or("Kaydedilecek çizim yok; önce bir parça çizdir.")?;
            let klasor = crate::araclar::klasor_coz("belgeler")?.join("Ajan").join("Çizimler");
            return match kaydet(hafiza, s, &p, &belge, tur, &klasor, iptal) {
                // SolidWorks kapanmis olabilir: parca bastan cizilip kaydedilir.
                Err(x) if x == ACIK_DEGIL => {
                    let r = s.cizdir(&p, None, iptal, durum)?;
                    rapor(&p, &r)?;
                    let yeni = r.kimlik.clone();
                    kilit(hafiza).isle(r.kimlik);
                    kaydet(hafiza, s, &p, &yeni, tur, &klasor, iptal).map(|m| format!("Parça SolidWorks'te açık değildi, yeniden çizdim. {m}"))
                }
                r => r,
            };
        }
        None => {}
    }
    if let Some(yeni) = son.and_then(|p| duzenle::uygula(tarif, &p)) {
        let yeni = yeni?;
        dogrula(&yeni)?;
        let r = s.cizdir(&yeni, Some(&belge), iptal, durum)?;
        let m = rapor(&yeni, &r)?;
        let mut h = kilit(hafiza);
        if h.adimlar.len() >= EN_COK_ADIM {
            h.adimlar.remove(0);
        }
        h.adimlar.push(yeni);
        h.isle(r.kimlik);
        return Ok(m);
    }
    let (p, yerel) = tarif::parcaya_cevir(tarif, sor)?;
    dogrula(&p)?;
    // Yerelde cozulen olculer kullanicinin kendi sozudur; cizim yeni belgede ve geri alinabilir.
    if iptal() || !yerel && !onayla(&ozet(&p)) || iptal() {
        return Err(IPTAL.into());
    }
    let r = s.cizdir(&p, None, iptal, durum)?;
    let m = rapor(&p, &r)?;
    let mut h = kilit(hafiza);
    h.adimlar = vec![p];
    h.isle(r.kimlik);
    Ok(m)
}

fn geri_al(hafiza: &Mutex<Hafiza>, s: &dyn Surucu, iptal: &dyn Fn() -> bool, durum: &dyn Fn(&str)) -> Result<String, String> {
    let (onceki, belge) = {
        let h = kilit(hafiza);
        match &h.adimlar[..] {
            [] => return Err("Geri alınacak çizim yok.".into()),
            [_] => (None, h.belge.clone()),
            [.., p, _] => (Some(p.clone()), h.belge.clone()),
        }
    };
    let Some(p) = onceki else {
        if !s.kapat(&belge, iptal)? {
            return Err(format!("\"{}\" değiştirilmiş, kaydedilmiş ya da başka yerde kullanılıyor olabilir; kapatmadım.", belge.baslik));
        }
        *kilit(hafiza) = Hafiza::bos();
        return Ok(format!("Çizim geri alındı, \"{}\" kapatıldı.", belge.baslik));
    };
    let r = s.cizdir(&p, Some(&belge), iptal, durum)?;
    let m = rapor(&p, &r)?;
    let mut h = kilit(hafiza);
    h.adimlar.pop();
    h.isle(r.kimlik);
    Ok(format!("Geri alındı. {m}"))
}

fn kaydet(
    hafiza: &Mutex<Hafiza>,
    s: &dyn Surucu,
    p: &Parca,
    belge: &Kimlik,
    tur: Tur,
    klasor: &Path,
    iptal: &dyn Fn() -> bool,
) -> Result<String, String> {
    std::fs::create_dir_all(klasor).map_err(|e| format!("Çizimler klasörü açılamadı: {e}"))?;
    let uzanti = match tur {
        Tur::Stl => "stl",
        Tur::Step => "step",
        Tur::Parca => "sldprt",
    };
    let yol = bos_yol(klasor, &dosya_adi(p), uzanti).ok_or("Çizimler klasöründe boş dosya adı bulunamadı.")?;
    let k = s.kaydet(belge, &yol, iptal)?;
    let mut h = kilit(hafiza);
    if h.belge == *belge {
        // Kaydettikten sonra da "kalınlığını 15 yap" son cizimi anlatir.
        h.isle(k);
    }
    Ok(format!("Kaydedildi: {}", yol.display()))
}

/// Govdeden kisa, dosya adina uygun ad: "100x60x10 mm plaka".
fn dosya_adi(p: &Parca) -> String {
    let o = ozet(&Parca::yalin(p.govde.clone())).replace('×', "x").replace('Ø', "");
    let o: String = o.chars().filter(|c| c.is_alphanumeric() || matches!(c, ' ' | ',' | '+')).take(60).collect();
    o.trim_end_matches([' ', ',', '+']).to_string()
}

/// Var olmayan ilk ad; bakilamayan ad dolu sayilir.
fn bos_yol(klasor: &Path, ad: &str, uzanti: &str) -> Option<PathBuf> {
    (1..1000)
        .map(|n| klasor.join(if n == 1 { format!("{ad}.{uzanti}") } else { format!("{ad} ({n}).{uzanti}") }))
        .find(|y| matches!(y.symlink_metadata(), Err(e) if e.kind() == std::io::ErrorKind::NotFound))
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
    if r.eski_kapandi == Some(false) {
        m.push_str(" Önceki belge değiştirilmiş ya da kaydedilmiş olabilir; açık bıraktım.");
    }
    Ok(m)
}

#[cfg(test)]
mod testler {
    #[test]
    fn cizim_istemeyen_istekte_modelin_duzenlemesi_sorulur() {
        assert!(!super::sayilari_istekte("delikleri kaldır", "ekrandaki yazıyı sil"));
        assert!(super::sayilari_istekte("delikleri kaldır", "parçadaki delikleri kaldır"));
        assert!(super::sayilari_istekte("kalınlığını 20 yap", "kalınlığı 20 olsun"));
    }

    use super::parca::*;
    use super::*;
    use std::cell::{Cell, RefCell};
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

    /// Beklenen sonucu veren sahte SolidWorks; cagrilari yazar.
    #[derive(Default)]
    struct Sahte {
        olan: RefCell<Vec<String>>,
        /// Kullanici belgeye dokunmus.
        dokunuldu: Cell<bool>,
        hata: Cell<bool>,
        no: Cell<u32>,
    }

    impl Surucu for Sahte {
        fn cizdir(&self, p: &Parca, eski: Option<&Kimlik>, _: &dyn Fn() -> bool, _: &dyn Fn(&str)) -> Result<Sonuc, String> {
            if self.hata.get() {
                return Err("SolidWorks meşgul".into());
            }
            self.no.set(self.no.get() + 1);
            let baslik = format!("Parça{}", self.no.get());
            self.olan.borrow_mut().push(format!("{baslik} <- {}: {}", eski.map_or("-", |e| &e.baslik), ozet(p)));
            let b = beklenen(p);
            Ok(Sonuc {
                kimlik: Kimlik { surec: 1, baslik: baslik.clone(), yol: String::new(), imza: Some("i".into()) },
                baslik,
                hacim: b.hacim,
                alt: b.alt,
                ust: b.ust,
                merkez: b.merkez.unwrap_or_default(),
                gevsek: vec![],
                eski_kapandi: eski.map(|_| !self.dokunuldu.get()),
            })
        }
        fn kapat(&self, k: &Kimlik, _: &dyn Fn() -> bool) -> Result<bool, String> {
            self.olan.borrow_mut().push(format!("kapat {}", k.baslik));
            Ok(!self.dokunuldu.get())
        }
        fn kaydet(&self, k: &Kimlik, yol: &Path, _: &dyn Fn() -> bool) -> Result<Kimlik, String> {
            std::fs::write(yol, &k.baslik).unwrap();
            Ok(Kimlik { yol: yol.display().to_string(), ..k.clone() })
        }
        fn adim(&self, a: Adim, _: &dyn Fn() -> bool, _: &dyn Fn(&str)) -> Result<String, String> {
            self.olan.borrow_mut().push(format!("{a:?}"));
            if a == Adim::Eskiz(None) { Err(HANGI_DUZLEM.into()) } else { Ok("oldu".into()) }
        }
    }

    fn de(h: &Mutex<Hafiza>, s: &Sahte, t: &str) -> Result<String, String> {
        ciz_ile(h, s, t, &red, &|_| panic!("onay sorulmamali"), &|| false, &|_| {})
    }

    #[test]
    fn modelden_gelen_tarif_onay_ister() {
        let (h, s) = (Mutex::new(Hafiza::bos()), Sahte::default());
        let model = |_: &str| Ok(r#"{"govde":{"tip":"boru","dis_cap":40,"ic_cap":30,"boy":60}}"#.to_string());
        let gorulen = RefCell::new(String::new());
        let t = "dış çapı 40 iç çapı 30 boyu 60 boru";
        let hayir = |o: &str| {
            *gorulen.borrow_mut() = o.to_string();
            false
        };
        assert_eq!(ciz_ile(&h, &s, t, &model, &hayir, &|| false, &|_| {}).unwrap_err(), IPTAL);
        assert_eq!(*gorulen.borrow(), "dış Ø40, iç Ø30, boy 60 mm boru");
        assert!(s.olan.borrow().is_empty() && !kilit(&h).tanir("boyunu 80 yap"));
        assert!(ciz_ile(&h, &s, t, &model, &|_| true, &|| false, &|_| {}).is_ok());
        // Sigmayan parca cizime gitmez.
        assert!(de(&h, &s, "10x10x10 plaka, ortada 20 mm delik").unwrap_err().contains("sığmıyor"));
        assert!(de(&h, &s, "  ").unwrap_err().contains("/ciz"));
        assert_eq!(s.olan.borrow().len(), 1);
    }

    #[test]
    fn son_cizim_duzenlenir_ve_geri_alinir() {
        let (h, s) = (Mutex::new(Hafiza::bos()), Sahte::default());
        assert!(de(&h, &s, "geri al").unwrap_err().contains("yok"));
        assert!(!kilit(&h).tanir("ortasına 8'lik delik aç") && !kilit(&h).tanir("geri al"));
        de(&h, &s, "100x60x10 plaka").unwrap();
        for m in ["ortasına 8'lik delik aç", "geri al", "STL olarak kaydet", "8'lik delik aç"] {
            assert!(kilit(&h).tanir(m), "{m}");
        }
        assert!(!kilit(&h).tanir("chrome'u aç") && !kilit(&h).tanir("100x60x10 plaka çiz"));
        assert!(de(&h, &s, "ortasına 8'lik delik aç").unwrap().contains("Ø8"));
        // Sigmayan ya da cizilemeyen duzenleme son cizimi bozmaz.
        assert!(de(&h, &s, "ortasına 70'lik delik aç").is_err());
        s.hata.set(true);
        assert!(de(&h, &s, "kalınlığını 15 yap").is_err());
        s.hata.set(false);
        s.dokunuldu.set(true);
        assert!(de(&h, &s, "delikleri 10 yap").unwrap().contains("açık bıraktım"));
        s.dokunuldu.set(false);
        assert!(de(&h, &s, "geri al").unwrap().starts_with("Geri alındı"));
        assert!(de(&h, &s, "çizimi geri al").is_ok());
        s.dokunuldu.set(true);
        assert!(de(&h, &s, "geri al").unwrap_err().contains("kapatmadım"));
        s.dokunuldu.set(false);
        assert!(de(&h, &s, "geri al").unwrap().contains("kapatıldı"));
        assert!(de(&h, &s, "geri al").is_err());
        let p = "100×60×10 mm plaka";
        assert_eq!(*s.olan.borrow(), [
            format!("Parça1 <- -: {p}"),
            format!("Parça2 <- Parça1: {p}; 1 delik Ø8 boydan, merkezde"),
            format!("Parça3 <- Parça2: {p}; 1 delik Ø10 boydan, merkezde"),
            format!("Parça4 <- Parça3: {p}; 1 delik Ø8 boydan, merkezde"),
            format!("Parça5 <- Parça4: {p}"),
            "kapat Parça5".into(),
            "kapat Parça5".into(),
        ]);
    }

    #[test]
    fn birkac_degisiklik_tek_cizim_ve_tek_geri_al() {
        let (h, s) = (Mutex::new(Hafiza::bos()), Sahte::default());
        de(&h, &s, "100x60x10 plaka").unwrap();
        let m = "kalınlığını 15 yap ve ortasına 8 mm delik aç, köşeleri 5 yuvarla";
        assert!(kilit(&h).tanir(m));
        de(&h, &s, m).unwrap();
        // Son degisiklik sigmiyor ya da eksik: oncekiler de uygulanmaz, SolidWorks'e gidilmez.
        for (m, neden) in [("boyunu 80 yap ve delikleri 90 yap", "sığmıyor"), ("boyunu 80 yap ve ortasına delik aç", "kaç mm")] {
            assert!(kilit(&h).tanir(m), "{m}");
            assert!(de(&h, &s, m).unwrap_err().contains(neden), "{m}");
        }
        assert!(!kilit(&h).tanir("boyunu 80 yap ve rengini kırmızı yap"));
        assert_eq!(kilit(&h).adimlar.len(), 2);
        assert!(de(&h, &s, "geri al").unwrap().contains("100×60×10 mm plaka. Hacim"));
        assert_eq!(*s.olan.borrow(), [
            "Parça1 <- -: 100×60×10 mm plaka",
            "Parça2 <- Parça1: 100×60×15 mm plaka; 1 delik Ø8 boydan, merkezde; köşeler R5",
            "Parça3 <- Parça2: 100×60×10 mm plaka",
        ]);
    }

    #[test]
    fn duzlem_sorusunun_cevabi_eskizi_acar() {
        let (h, s) = (Mutex::new(Hafiza::bos()), Sahte::default());
        let yap = |a| adim_ile(&h, &s, a, &|| false, &|_| {});
        assert_eq!(kilit(&h).duzlem_cevabi("ön"), None);
        assert!(yap(Adim::Duzlem(adim::Duzlem::On)).is_ok());
        assert_eq!(kilit(&h).duzlem_cevabi("ön"), None);
        assert_eq!(yap(Adim::Eskiz(None)).unwrap_err(), HANGI_DUZLEM);
        let k = kilit(&h).duzlem_cevabi("Üst düzlem.").unwrap();
        assert_eq!(k, "/ciz Üst düzlemde sketch aç");
        assert_eq!(adim::coz(k.trim_start_matches("/ciz ")).unwrap().0, Adim::Eskiz(Some(adim::Duzlem::Ust)));
        assert_eq!(kilit(&h).duzlem_cevabi("evet"), None);
        if let Some(eski) = Instant::now().checked_sub(SORU_SURE) {
            kilit(&h).soru = Some(eski);
            assert_eq!(kilit(&h).duzlem_cevabi("üst"), None);
        }
        // Adim son cizimi ve gecmisini degistirmez.
        assert!(kilit(&h).adimlar.is_empty() && kilit(&h).an.is_none());
    }

    /// Adim cumlesi baska bir ozellige kapilmadan `/ciz`e gider; belirsiz olan modele kalir.
    #[test]
    fn adim_cumlesi_cizim_komutudur() {
        for m in ["SolidWorks'te yeni parça aç", "ön düzlemde sketch aç", "Sketch'i bitir.", "sağ düzlemi seç", "SolidWorks'te çizgi aracını seç"] {
            assert!(crate::zamanla::cumle(m).is_none() && crate::calis::bul::niyet(m).is_none(), "{m}");
            assert_eq!(crate::dogal::komut(m), Some(format!("/ciz {m}")), "{m}");
        }
        for m in ["yeni parça aç", "yeni dosya aç", "çizgi aracını seç", "skeç aç", "SolidWorks'ü aç"] {
            assert_eq!(crate::dogal::komut(m), None, "{m}");
        }
        use crate::dogal::{izin, Izin};
        assert_eq!(izin("/ciz ön düzlemde sketch aç", "önden bir sketch açıver"), Izin::Dogrudan);
        assert_eq!(izin("/ciz yeni parça aç", "yeni parça aç"), Izin::Onay);
    }

    #[test]
    fn yalin_geri_al_yalniz_son_is_cizimken() {
        let (h, s) = (Mutex::new(Hafiza::bos()), Sahte::default());
        de(&h, &s, "100x60x10 plaka").unwrap();
        kilit(&h).son_is = false;
        assert!(!kilit(&h).tanir("geri al") && kilit(&h).tanir("çizimi geri al"));
        // Araya baska is girdi: olcu ve kaydetme sozu acikca cizimi anlatmali.
        assert!(!kilit(&h).tanir("kalınlığını 15 yap") && kilit(&h).tanir("ortasına 8 mm delik aç"));
        assert!(!kilit(&h).tanir("çizimi kaydet") && kilit(&h).tanir("STL olarak kaydet"));
        de(&h, &s, "kalınlığını 15 yap").unwrap();
        assert!(kilit(&h).tanir("geri al"));
        // Eski cizim konusmaya karismaz.
        if let Some(eski) = Instant::now().checked_sub(GERI_SURE) {
            kilit(&h).an = Some(eski);
            assert!(!kilit(&h).tanir("geri al") && kilit(&h).tanir("kalınlığını 20 yap"));
        }
        if let Some(eski) = Instant::now().checked_sub(CUMLE_SURE) {
            kilit(&h).an = Some(eski);
            assert!(!kilit(&h).tanir("kalınlığını 20 yap") && !kilit(&h).tanir("STL olarak kaydet"));
            assert!(kilit(&h).tanir("parçanın ortasına 9 mm delik aç") && kilit(&h).tanir("parçayı STL olarak kaydet"));
        }
    }

    #[test]
    fn son_cizim_yeniden_acilista_hatirlanir() {
        let (h, s) = (Mutex::new(Hafiza::bos()), Sahte::default());
        de(&h, &s, "100x60x10 plaka").unwrap();
        de(&h, &s, "ortasına 8 mm delik aç").unwrap();
        let m = kilit(&h).yaz(1000).unwrap();
        let y = Hafiza::oku(&m, 2000).unwrap();
        assert!(y.adimlar == kilit(&h).adimlar && y.belge == kilit(&h).belge);
        assert!(y.tanir("köşelere 6 mm delik, kenardan 10") && y.tanir("çizimi geri al"));
        assert!(!y.tanir("geri al") && !y.tanir("kalınlığını 15 yap") && !y.tanir("STL olarak kaydet"));
        let y = Mutex::new(y);
        de(&y, &s, "kalınlığını 15 yap").unwrap();
        assert_eq!(kilit(&y).adimlar.len(), 3);
        // Eski, bozuk ya da olcusu gecersiz kayit yok sayilir.
        assert!(Hafiza::oku(&m, 1000 + HATIRLA.as_secs()).is_none() && Hafiza::oku("{", 0).is_none());
        assert!(Hafiza::oku(&m.replace("100.0", "-1.0"), 2000).is_none());
    }

    /// Cumleler cizime gelmeden baska bir aninda komuta kapilmasin.
    #[test]
    fn duzenleme_cumlesi_baska_komut_degil() {
        for m in ["ortasına 8'lik delik aç", "kalınlığını 15 yap", "boyunu 80 yap", "delikleri kaldır", "kenarlarını 2 yuvarla", "STL olarak kaydet",
            "parçayı kaydet", "geri al"] {
            assert!(crate::aninda::sinifla(m).is_none() && crate::zamanla::cumle(m).is_none(), "{m}");
            assert_eq!(crate::dogal::komut(m), None, "{m}");
        }
    }

    #[test]
    fn kaydetme_uste_yazmaz() {
        let (h, s) = (Mutex::new(Hafiza::bos()), Sahte::default());
        assert!(de(&h, &s, "STL olarak kaydet").unwrap_err().contains("çizim yok"));
        de(&h, &s, "12,5x60x10 plaka, ortada 5 mm delik").unwrap();
        let k = std::env::temp_dir().join(format!("ajan-cad-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&k);
        let klasor = k.join("Ajan").join("Çizimler");
        let kaydet = |tur| {
            let p = kilit(&h).adimlar[0].clone();
            let b = kilit(&h).belge.clone();
            kaydet(&h, &s, &p, &b, tur, &klasor, &|| false).unwrap()
        };
        let ilk = klasor.join("12,5x60x10 mm plaka.stl");
        assert_eq!(kaydet(Tur::Stl), format!("Kaydedildi: {}", ilk.display()));
        std::fs::write(&ilk, "eski").unwrap();
        assert!(kaydet(Tur::Stl).ends_with("plaka (2).stl"));
        assert_eq!(std::fs::read_to_string(&ilk).unwrap(), "eski");
        assert!(kaydet(Tur::Step).ends_with("plaka.step") && kaydet(Tur::Parca).ends_with("plaka.sldprt"));
        assert!(kilit(&h).belge.yol.ends_with("plaka.sldprt"));
        std::fs::remove_dir_all(&k).unwrap();
        let mil = oku(r#"{"govde":{"tip":"mil","kademeler":[{"cap":20,"boy":30},{"cap":30,"boy":50}]}}"#);
        assert_eq!(dosya_adi(&mil), "kademeli mil 20x30 + 30x50 mm");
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
            let b = Instant::now();
            let o = RefCell::new(String::new());
            let r = ciz_ile(&Mutex::new(Hafiza::bos()), &Sahte::default(), t, &|i| crate::model::claude_duz_sor("sonnet", i, &|| false),
                &|x| { *o.borrow_mut() = x.into(); false }, &|| false, &|_| {});
            println!("{t}\n   {:?} özet: {}\n   {r:?}", b.elapsed(), o.borrow());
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
            kimlik: Kimlik::default(),
            eski_kapandi: None,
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
