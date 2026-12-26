//! Nobetci (`/bekle`): bir sey bitince haber verir, istenirse bilgisayari uyutur ya da kapatir.
//! `/bekle indirme bitince uyut`, `/bekle program opera kapanınca`, `/bekle render bitince kapat`.
//!
//! Uyutma/kapatma yalniz kullanici acikca yazdiysa, kosul kesin gerceklestiyse, 60 sn'lik geri
//! sayimda vazgecilmediyse ve o surede fare/klavye kullanilmadiysa yapilir. Kosul belirsiz
//! bittiyse (cokme, silinen dosya, iptal edilen indirme) yalniz haber verilir.
use guvenlik::fold;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

const EN_COK: usize = 5;
const EN_UZUN: Duration = sn(12 * 3600);
const YOKLAMA: Duration = sn(2);
const GERI_SAYIM: Duration = sn(60);
/// Bir yoklama bundan uzun surduyse bilgisayar uyumustur; surekli olcumler bastan baslar.
const KOPUKLUK: Duration = sn(15);

const INDIRME_BASLAMA: Duration = sn(120);
/// Yarim dosya kaybolduktan sonra asil dosyanin belirmesi icin taninan sure.
const INDIRME_PAY: Duration = sn(15);
const INDIRME_SABIT: Duration = sn(4);
/// Bu kadar buyumeyen .tmp indirme sayilmaz (baska programlarin artigi).
const TMP_BAYAT: Duration = sn(60);
const DOSYA_SABIT: Duration = sn(10);
const DOSYA_PAY: Duration = sn(15);
const DOSYA_DEGISMEDI: Duration = sn(120);
/// Kendini yeniden baslatan program kapanmis sayilmasin.
const KAPANIS_PAY: Duration = sn(5);
/// Programin yuku cekirdek cinsinden (1.0 = bir cekirdek dolu), toplam yuk 0-1 arasi oran.
const PROGRAM_ESIK: (f64, f64) = (0.7, 0.3);
const TOPLAM_ESIK: (f64, f64) = (0.25, 0.10);
const YUKSEK_SURE: Duration = sn(10);
const DUSUK_SURE: Duration = sn(60);

const ORNEK: &str = "Örnekler:\n\
    `/bekle indirme bitince uyut`\n\
    `/bekle program opera kapanınca`\n\
    `/bekle render bitince kapat`\n\
    `/bekle işlemci blender düşünce haber ver`\n\
    `/bekle dosya \"C:\\Videolar\\son.mp4\" oluşunca`\n\
    `/bekle liste`, `/bekle iptal 1`";

type Bildir = Arc<dyn Fn(&str) + Send + Sync>;
/// Surec bittiyse cikis kodu.
type Cikis = Box<dyn Fn() -> Option<u32> + Send>;

const fn sn(s: u64) -> Duration {
    Duration::from_secs(s)
}

fn kilit<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

// ---------------------------------------------------------------------------
// Dis dunya (testte sahtesi verilir; gercek uyutma/kapatma yalniz `Gercek`tedir)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Eylem {
    Haber,
    Uyut,
    Kapat,
}

impl Eylem {
    fn gelecek(self) -> &'static str {
        match self {
            Eylem::Haber => "haber vereceğim",
            Eylem::Uyut => "bilgisayarı uyutacağım",
            Eylem::Kapat => "bilgisayarı kapatacağım",
        }
    }

    fn olumsuz(self) -> &'static str {
        match self {
            Eylem::Haber => "",
            Eylem::Uyut => " Bilgisayarı uyutmadım.",
            Eylem::Kapat => " Bilgisayarı kapatmadım.",
        }
    }
}

/// (boy, degisme zamani)
type Damga = (u64, u64);

#[derive(Clone, Debug)]
struct Surec {
    pid: u32,
    ust: u32,
    /// Kucuk harfli exe adi.
    ad: String,
}

trait Ortam: Send + Sync {
    fn simdi(&self) -> Duration;
    fn uyu(&self, sure: Duration);
    fn indirilenler(&self) -> Option<PathBuf>;
    /// Klasordeki dosyalar (alt klasorler haric).
    fn dosyalar(&self, klasor: &Path) -> Option<Vec<(String, Damga)>>;
    fn dosya(&self, yol: &Path) -> Option<Damga>;
    /// Dosyayi yazmak icin acik tutan baska program var mi.
    fn yazan_var(&self, yol: &Path) -> bool;
    fn surecler(&self) -> Option<Vec<Surec>>;
    /// (baslangic, kullanilan islemci suresi), 100 ns.
    fn surec_cpu(&self, pid: u32) -> Option<(u64, u64)>;
    fn cikis(&self, pid: u32) -> Option<Cikis>;
    /// (mesgul, toplam), butun cekirdekler.
    fn toplam_cpu(&self) -> Option<(u64, u64)>;
    fn on_pid(&self) -> Option<u32>;
    /// Son fare/klavye kullanimindan beri gecen sure.
    fn bosta(&self) -> Option<Duration>;
    fn eylem(&self, e: Eylem) -> Result<(), String>;
}

// ---------------------------------------------------------------------------
// Komut cozme
// ---------------------------------------------------------------------------

#[derive(Debug, PartialEq)]
enum Kosul {
    Indirme,
    Program(Vec<String>),
    /// None: butun bilgisayarin yuku.
    Islemci(Option<String>),
    Render,
    Dosya(PathBuf),
}

const BITIS: &[&str] = &["bitince", "bittiginde", "tamamlaninca", "tamamlandiginda", "olunca", "oldugunda"];
const KAPANIS: &[&str] = &["kapaninca", "kapandiginda", "cikinca"];
const INIS: &[&str] = &["inince", "indiginde"];
const DUSUS: &[&str] = &["dusunce", "dustugunde", "bosalinca", "bosaldiginda", "sakinlesince"];
const OLUSUM: &[&str] = &["olusunca", "olustugunda", "gelince", "geldiginde", "yazilinca"];
const YOL: &str = "<yol>";

fn anlasilmadi(neden: &str) -> String {
    format!("{neden}\n{ORNEK}")
}

/// Tirnak icindeki yolu ayirir, yerine `<yol>` koyar.
fn yolu_ayir(s: &str) -> Result<(Option<String>, String), String> {
    let tirnak = |c: char| matches!(c, '"' | '“' | '”' | '„' | '«' | '»');
    let mut p = s.splitn(3, tirnak);
    let bas = p.next().unwrap_or("");
    let Some(yol) = p.next() else { return Ok((None, s.into())) };
    let Some(son) = p.next() else { return Err(anlasilmadi("Yolun kapanış tırnağı eksik.")) };
    if son.contains(tirnak) {
        return Err(anlasilmadi("Tek bir dosya yolu verebilirsin."));
    }
    Ok((Some(yol.trim().into()), format!("{bas} {YOL} {son}")))
}

fn eylem_coz(kelimeler: &[&str]) -> Result<Eylem, String> {
    const DOLGU: &[&str] =
        &["bana", "ve", "sonra", "lutfen", "bilgisayari", "bilgisayarimi", "pcyi", "pc'yi", "pc", ","];
    let k: Vec<&str> = kelimeler.iter().copied().filter(|k| !DOLGU.contains(k)).collect();
    match k.as_slice() {
        [] if kelimeler.is_empty() => Ok(Eylem::Haber),
        ["haber"] | ["haber", "ver" | "et"] | ["bildir"] => Ok(Eylem::Haber),
        ["uyut"] | ["haber", "ver", "uyut"] => Ok(Eylem::Uyut),
        ["kapat"] | ["haber", "ver", "kapat"] => Ok(Eylem::Kapat),
        _ => Err(anlasilmadi(&format!(
            "`{}` eylemini anlamadım; `haber ver`, `uyut` ya da `kapat` yazabilirsin.",
            kelimeler.join(" ")
        ))),
    }
}

/// "opera, chrome ve blender.exe" -> adlar.
fn adlari_coz(kelimeler: &[&str]) -> Result<Vec<String>, String> {
    let mut adlar = Vec::new();
    for g in kelimeler.split(|k| matches!(*k, "," | "ve")) {
        let ad = g.join(" ");
        // "opera'nın" -> "opera"
        let ad = ad.split(['\'', '’']).next().unwrap_or("").trim();
        let ad = ad.strip_suffix(".exe").unwrap_or(ad);
        if ad.is_empty() || ad == YOL {
            return Err(anlasilmadi("Program adını anlamadım."));
        }
        if !adlar.iter().any(|a| a == ad) {
            adlar.push(ad.to_string());
        }
    }
    Ok(adlar)
}

fn coz(arg: &str) -> Result<(Kosul, Eylem), String> {
    let (yol, metin) = yolu_ayir(arg)?;
    let metin = fold(&metin.replace(',', " , "));
    let k: Vec<&str> = metin.split_whitespace().map(|k| k.trim_matches(['.', '!', '?', ';'])).filter(|k| !k.is_empty()).collect();
    let baglac = |k: &str| [BITIS, KAPANIS, INIS, DUSUS, OLUSUM].iter().any(|t| t.contains(&k));

    let (mut sol, bag, eylem) = match k.iter().position(|k| baglac(k)) {
        Some(i) => (&k[..i], k[i], eylem_coz(&k[i + 1..])?),
        None => {
            // Baglacsiz "program x kapat" belirsizdir: uyutma/kapatma ancak "… bitince" ile olur.
            if k.iter().any(|k| ["uyut", "uyku", "kapat", "kapan"].iter().any(|e| k.starts_with(e))) {
                return Err(anlasilmadi("Neyi bekleyeceğimi anlamadım; `… bitince uyut` gibi yaz."));
            }
            let son = k.iter().position(|k| matches!(*k, "haber" | "bildir")).unwrap_or(k.len());
            let son = if son > 0 && k[son - 1] == "bana" { son - 1 } else { son };
            (&k[..son], "", eylem_coz(&k[son..])?)
        }
    };
    if matches!(bag, "olunca" | "oldugunda") {
        // "indirme tamam olunca"
        match sol.split_last() {
            Some((&("tamam" | "hazir" | "bos"), bas)) => sol = bas,
            _ => return Err(anlasilmadi("Neyi bekleyeceğimi anlamadım.")),
        }
    }
    let uyar = |izinli: &[&[&str]], kosul: Kosul| {
        if bag.is_empty() || BITIS.contains(&bag) || izinli.iter().any(|t| t.contains(&bag)) {
            Ok((kosul, eylem))
        } else {
            Err(anlasilmadi(&format!("`{bag}` bu koşulla kullanılmaz.")))
        }
    };
    const PROGRAM: &[&str] = &["program", "programi", "uygulama", "uygulamasi"];
    const RENDER: &[&str] = &["render", "renderi", "render'i"];
    match sol {
        ["dosya", y] | [y, "dosyasi"] | [y] if *y == YOL => {
            let yol = PathBuf::from(yol.unwrap_or_default());
            if !yol.is_absolute() || yol.file_name().is_none() {
                return Err(anlasilmadi("Dosyanın tam yolunu yaz."));
            }
            uyar(&[INIS, OLUSUM], Kosul::Dosya(yol))
        }
        _ if yol.is_some() => Err(anlasilmadi("Tırnak yalnız `dosya \"<yol>\"` için kullanılır.")),
        ["dosya", ..] => Err(anlasilmadi("Dosyanın tam yolunu tırnak içinde yaz.")),
        ["indirme" | "indirmem" | "indirmeler" | "indirmelerim" | "download"] => uyar(&[INIS], Kosul::Indirme),
        ["islemci" | "cpu"] => uyar(&[DUSUS], Kosul::Islemci(None)),
        [r] if RENDER.contains(r) => uyar(&[], Kosul::Render),
        ["islemci" | "cpu", ad @ ..] => tek_ad(ad).and_then(|a| uyar(&[DUSUS], Kosul::Islemci(Some(a)))),
        [r, ad @ ..] | [ad @ .., r] if RENDER.contains(r) => {
            tek_ad(ad).and_then(|a| uyar(&[], Kosul::Islemci(Some(a))))
        }
        [p, ad @ ..] | [ad @ .., p] if PROGRAM.contains(p) => {
            adlari_coz(ad).and_then(|a| uyar(&[KAPANIS], Kosul::Program(a)))
        }
        [_, ..] if KAPANIS.contains(&bag) => Ok((Kosul::Program(adlari_coz(sol)?), eylem)),
        _ => Err(anlasilmadi("Neyi bekleyeceğimi anlamadım.")),
    }
}

/// `/` yazilmadan da beklemeye cevrilebilecek kadar acik mi: bilinen kosul, baglac ve eylem.
pub fn net_mi(metin: &str) -> bool {
    let f = fold(metin);
    // "hata çıkınca", "ekran kapanınca": cikan ya da kapanan sey program degildir.
    let donanim = f.split_whitespace().next().is_some_and(|k| ["ekran", "monitor", "kapak", "kapag", "isik"].iter().any(|d| k.starts_with(d)));
    if (donanim || f.contains(" cikinca")) && !f.split_whitespace().any(|k| k.starts_with("program") || k.starts_with("uygulama") || k.contains(".exe")) {
        return false;
    }
    f.split_whitespace().any(|k| [BITIS, KAPANIS, INIS, DUSUS, OLUSUM].iter().any(|t| t.contains(&k))) && coz(metin).is_ok()
}

fn tek_ad(k: &[&str]) -> Result<String, String> {
    match adlari_coz(k)?.as_slice() {
        [a] => Ok(a.clone()),
        _ => Err(anlasilmadi("İşlemci için tek program yazabilirsin.")),
    }
}

// ---------------------------------------------------------------------------
// Izleyiciler: her yoklamada tek adim
// ---------------------------------------------------------------------------

#[derive(Debug, PartialEq)]
enum Hal {
    Suruyor,
    Tamam(String),
    /// Kosulun gerceklestigi soylenemez: eylem yapilmaz.
    Belirsiz(String),
}

/// Hatirlanan andan beri `sure` gecti mi; ilk cagri ani hatirlar.
fn doldu(an: &mut Option<Duration>, simdi: Duration, sure: Duration) -> bool {
    simdi.saturating_sub(*an.get_or_insert(simdi)) >= sure
}

fn yarim_mi(ad: &str) -> bool {
    let ad = ad.to_lowercase();
    [".crdownload", ".part", ".partial", ".opdownload", ".tmp"].iter().any(|u| ad.ends_with(u))
}

/// Tarayicinin asil adi bilinmeden kullandigi ad.
fn gecici_ad(ad: &str) -> bool {
    let ad = ad.to_lowercase();
    ad.ends_with(".tmp") || ad.starts_with("unconfirmed ")
}

/// `yarim` indirmenin sonucu `asil` olabilir mi.
fn eslesir(yarim: &str, asil: &str) -> bool {
    if gecici_ad(yarim) {
        return true;
    }
    let (yarim, asil) = (yarim.to_lowercase(), asil.to_lowercase());
    let (govde, uzanti) = yarim.rsplit_once('.').unwrap_or((&yarim, ""));
    // Firefox .part adina rastgele harf katar; geriye uzanti kalir.
    govde == asil || uzanti == "part" && son_uzanti(govde) == son_uzanti(&asil)
}

fn son_uzanti(ad: &str) -> Option<&str> {
    ad.rsplit_once('.').map(|(_, u)| u)
}

/// Rastgele adli `.part` yalniz uzantisiyla eslesir: ayni uzantidan biten sayisi inenden coksa biri iptal edilmistir.
fn eksik_part<'a>(biten: &'a [(String, Duration)], inen: &[&str]) -> Option<&'a (String, Duration)> {
    let part = |ad: &str| ad.to_lowercase().strip_suffix(".part").map(|g| son_uzanti(g).map(String::from));
    biten.iter().find(|b| {
        let Some(u) = part(&b.0) else { return false };
        let ayni: HashSet<&str> = biten.iter().filter(|x| part(&x.0).as_ref() == Some(&u)).map(|x| x.0.as_str()).collect();
        ayni.len() > inen.iter().filter(|i| son_uzanti(&i.to_lowercase()) == u.as_deref()).count()
    })
}

struct Indirme {
    klasor: PathBuf,
    bas: Duration,
    /// Baslangicta var olan dosyalar; bunlar "inen" sayilmaz.
    ilk: HashMap<String, Damga>,
    /// Buyumeyen eski yarim dosyalar ve boylari.
    bayat: HashMap<String, u64>,
    /// Suren indirmeler: boy ve son buyume ani.
    aktif: HashMap<String, (u64, Duration)>,
    biten: Vec<(String, Duration)>,
    /// Baslangictan sonra gorulen/degisen asil dosyalar: (damga, son gorulme ani).
    asil_goruldu: HashMap<String, (Damga, Duration)>,
    bos: Option<Duration>,
    sabit: HashMap<String, (u64, Duration)>,
    okunamadi: Option<Duration>,
}

impl Indirme {
    fn yeni(o: &dyn Ortam) -> Result<Self, String> {
        let klasor = o.indirilenler().ok_or("İndirilenler klasörü bulunamadı.")?;
        let liste = o.dosyalar(&klasor).ok_or_else(|| format!("İndirilenler klasörü okunamadı: {}", klasor.display()))?;
        let bas = o.simdi();
        let (mut ilk, mut bayat, mut aktif) = (HashMap::new(), HashMap::new(), HashMap::new());
        for (ad, d) in liste {
            if !yarim_mi(&ad) {
                ilk.insert(ad, d);
            } else if o.yazan_var(&klasor.join(&ad)) {
                aktif.insert(ad, (d.0, bas));
            } else {
                bayat.insert(ad, d.0);
            }
        }
        Ok(Indirme {
            klasor,
            bas,
            ilk,
            bayat,
            aktif,
            biten: vec![],
            asil_goruldu: HashMap::new(),
            bos: None,
            sabit: HashMap::new(),
            okunamadi: None,
        })
    }

    fn eslesir_biten(&self, biten: &(String, Duration), asil: &str) -> bool {
        if !eslesir(&biten.0, asil) {
            return false;
        }
        if !gecici_ad(&biten.0) {
            return true;
        }
        self.asil_goruldu.get(asil).is_some_and(|(_, t)| *t >= biten.1)
    }

    fn yokla(&mut self, o: &dyn Ortam) -> Hal {
        let simdi = o.simdi();
        let Some(liste) = o.dosyalar(&self.klasor) else {
            return if doldu(&mut self.okunamadi, simdi, sn(30)) {
                Hal::Belirsiz("İndirilenler klasörü okunamıyor.".into())
            } else {
                Hal::Suruyor
            };
        };
        self.okunamadi = None;
        let (yarim, asil): (Vec<_>, Vec<_>) = liste.into_iter().partition(|(ad, _)| yarim_mi(ad));
        let mut inen: Vec<&str> = Vec::new();
        for (ad, d) in &asil {
            if d.0 > 0 && self.ilk.get(ad) != Some(d) {
                if self.asil_goruldu.get(ad).map(|x| x.0) != Some(*d) {
                    self.asil_goruldu.insert(ad.clone(), (*d, simdi));
                }
                inen.push(ad.as_str());
            }
        }

        let mut yeni_gercek = false;
        for (ad, (boy, _)) in &yarim {
            if let Some(a) = self.aktif.get_mut(ad) {
                if a.0 != *boy {
                    *a = (*boy, simdi);
                }
            } else if self.bayat.get(ad) != Some(boy) {
                self.bayat.remove(ad);
                self.aktif.insert(ad.clone(), (*boy, simdi));
                yeni_gercek |= !gecici_ad(ad);
            }
        }
        let bayatlar: Vec<String> = self
            .aktif
            .iter()
            .filter(|(ad, (_, t))| ad.to_lowercase().ends_with(".tmp") && simdi.saturating_sub(*t) >= TMP_BAYAT)
            .map(|(ad, _)| ad.clone())
            .collect();
        for ad in bayatlar {
            if let Some((boy, _)) = self.aktif.remove(&ad) {
                self.bayat.insert(ad, boy);
            }
        }
        let var: HashSet<&str> = yarim.iter().map(|(ad, _)| ad.as_str()).collect();
        let biten = &mut self.biten;
        self.aktif.retain(|ad, _| {
            let kaldi = var.contains(ad.as_str());
            // "Unconfirmed 1.crdownload" -> "film.mkv.crdownload" yalniz ad degisikligidir.
            if !kaldi && !(gecici_ad(ad) && yeni_gercek) {
                biten.push((ad.clone(), simdi));
            }
            kaldi
        });
        // Duruyor sanilan indirme iki yoklama arasinda bitmis olabilir.
        self.bayat.retain(|ad, _| {
            let kaldi = var.contains(ad.as_str());
            if !kaldi && !gecici_ad(ad) && inen.iter().any(|i| eslesir(ad, i)) {
                biten.push((ad.clone(), simdi));
            }
            kaldi
        });

        if !self.aktif.is_empty() {
            self.bos = None;
            return Hal::Suruyor;
        }
        if self.biten.is_empty() {
            return if simdi.saturating_sub(self.bas) >= INDIRME_BASLAMA {
                Hal::Belirsiz(format!("{} klasöründe süren bir indirme görmedim; beklemeyi bıraktım.", self.klasor.display()))
            } else {
                Hal::Suruyor
            };
        }
        let sonuc: HashSet<&str> =
            inen.iter().copied().filter(|i| self.biten.iter().any(|b| self.eslesir_biten(b, i))).collect();
        let kayip = self
            .biten
            .iter()
            .find(|b| !inen.iter().any(|i| self.eslesir_biten(b, i)) && !(b.0.to_lowercase().ends_with(".tmp") && !sonuc.is_empty()))
            .or_else(|| eksik_part(&self.biten, &inen));
        if let Some((kayip, _)) = kayip.cloned() {
            if !doldu(&mut self.bos, simdi, INDIRME_PAY) {
                return Hal::Suruyor;
            }
            if self.biten.iter().all(|(b, _)| b.to_lowercase().ends_with(".tmp")) {
                // Baska bir programin gecici dosyasiymis.
                self.biten.clear();
                self.bos = None;
                return Hal::Suruyor;
            }
            return Hal::Belirsiz(format!("İndirme tamamlanmadan kayboldu, iptal edilmiş olabilir ({kayip})."));
        }
        let mut hepsi_sabit = true;
        for ad in &sonuc {
            let yol = self.klasor.join(ad);
            let boy = o.dosya(&yol).map_or(0, |d| d.0);
            let s = self.sabit.entry(ad.to_string()).or_insert((boy, simdi));
            if s.0 != boy {
                *s = (boy, simdi);
            }
            hepsi_sabit &= boy > 0 && simdi.saturating_sub(s.1) >= INDIRME_SABIT && !o.yazan_var(&yol);
        }
        if !hepsi_sabit {
            return Hal::Suruyor;
        }
        let mut adlar: Vec<&str> = sonuc.into_iter().collect();
        adlar.sort_unstable();
        Hal::Tamam(format!("İndirme bitti ({}).", adlar.join(", ")))
    }
}

enum Kapanis {
    Normal,
    Kod(u32),
    Bilinmiyor,
}

/// Bir exe adinin butun surecleri. Nasil kapandigina kok surecin cikis kodu karar verir:
/// tarayici gibi programlar cocuk sureclerini zaten oldurerek kapatir.
struct Takip {
    ad: String,
    kokler: HashMap<u32, Option<Cikis>>,
    hatali: Option<u32>,
    bilinmiyor: bool,
    yok: Option<Duration>,
}

impl Takip {
    fn yeni(o: &dyn Ortam, ad: String) -> Self {
        let mut t = Takip { ad, kokler: HashMap::new(), hatali: None, bilinmiyor: false, yok: None };
        if let Some(s) = o.surecler() {
            t.bak(o, &s);
        }
        t
    }

    fn bak(&mut self, o: &dyn Ortam, hepsi: &[Surec]) -> Option<Kapanis> {
        let benim: HashMap<u32, u32> = hepsi.iter().filter(|s| s.ad == self.ad).map(|s| (s.pid, s.ust)).collect();
        if !benim.is_empty() {
            self.yok = None;
            let kok: Vec<u32> = benim
                .iter()
                .filter(|(pid, ust)| {
                    self.kokler.contains_key(pid) || !benim.contains_key(ust) && !self.kokler.contains_key(ust)
                })
                .map(|(pid, _)| *pid)
                .collect();
            // Kok gitti, yetim cocuklar ya da baska bir kok hala aciksa hata kodu saklanir.
            if !kok.is_empty() {
                let hatali = &mut self.hatali;
                let bilinmiyor = &mut self.bilinmiyor;
                self.kokler.retain(|pid, c| {
                    if kok.contains(pid) {
                        return true;
                    }
                    match c.as_ref() {
                        None => {
                            *bilinmiyor = true;
                            false
                        }
                        Some(f) => match f() {
                            Some(0) => false,
                            Some(k) => {
                                hatali.get_or_insert(k);
                                false
                            }
                            None => true,
                        },
                    }
                });
                for pid in kok {
                    self.kokler.entry(pid).or_insert_with(|| o.cikis(pid));
                }
            }
            return None;
        }
        if !doldu(&mut self.yok, o.simdi(), KAPANIS_PAY) {
            return None;
        }
        if let Some(k) = self.hatali {
            return Some(Kapanis::Kod(k));
        }
        let mut sonuc = if self.kokler.is_empty() && !self.bilinmiyor { Kapanis::Bilinmiyor } else { Kapanis::Normal };
        if self.bilinmiyor {
            sonuc = Kapanis::Bilinmiyor;
        }
        for c in self.kokler.values() {
            match c.as_ref().and_then(|c| c()) {
                Some(0) => {}
                Some(k) => return Some(Kapanis::Kod(k)),
                None => sonuc = Kapanis::Bilinmiyor,
            }
        }
        Some(sonuc)
    }
}

fn kapanis_hali(ad: &str, k: Kapanis) -> Hal {
    match k {
        Kapanis::Normal => Hal::Tamam(format!("{ad} kapandı.")),
        Kapanis::Kod(k) => Hal::Belirsiz(format!("{ad} hatayla kapandı ya da zorla sonlandırıldı (kod 0x{k:X}).")),
        Kapanis::Bilinmiyor => Hal::Belirsiz(format!("{ad} kapandı ama düzgün kapanıp kapanmadığı okunamadı.")),
    }
}

struct Program {
    kalan: Vec<Takip>,
    belirsiz: Option<String>,
    adlar: String,
}

impl Program {
    fn yokla(&mut self, o: &dyn Ortam) -> Hal {
        let Some(s) = o.surecler() else { return Hal::Suruyor };
        let belirsiz = &mut self.belirsiz;
        self.kalan.retain_mut(|t| match t.bak(o, &s).map(|k| kapanis_hali(&t.ad, k)) {
            None => true,
            Some(Hal::Belirsiz(m)) => {
                belirsiz.get_or_insert(m);
                false
            }
            Some(_) => false,
        });
        if !self.kalan.is_empty() {
            return Hal::Suruyor;
        }
        match self.belirsiz.take() {
            Some(m) => Hal::Belirsiz(m),
            None => Hal::Tamam(format!("{} kapandı.", self.adlar)),
        }
    }
}

/// Surec basina son okuma: (baslangic, sure).
type CpuOkuma = HashMap<u32, (u64, u64)>;

/// Iki okuma arasinda harcanan sure (100 ns). Arada dogan surec bastan sayilir.
fn cpu_farki(eski: &CpuOkuma, yeni: &CpuOkuma) -> u64 {
    yeni.iter()
        .map(|(pid, (bas, sure))| match eski.get(pid) {
            Some((b, s)) if b == bas => sure.saturating_sub(*s),
            _ => *sure,
        })
        .sum()
}

struct Islemci {
    takip: Option<Takip>,
    okuma: CpuOkuma,
    toplam: Option<(u64, u64)>,
    son: Option<Duration>,
    yuksek: Option<Duration>,
    yukseldi: bool,
    dusuk: Option<Duration>,
}

impl Islemci {
    fn yeni(takip: Option<Takip>, yukseldi: bool) -> Self {
        Islemci { takip, okuma: HashMap::new(), toplam: None, son: None, yuksek: None, yukseldi, dusuk: None }
    }

    fn yokla(&mut self, o: &dyn Ortam) -> Hal {
        let simdi = o.simdi();
        let gecen = self.son.map(|s| simdi.saturating_sub(s));
        let yuk = if let Some(t) = self.takip.as_mut() {
            let Some(s) = o.surecler() else { return Hal::Suruyor };
            if let Some(k) = t.bak(o, &s) {
                return match (kapanis_hali(&t.ad, k), self.yukseldi) {
                    (Hal::Tamam(m), false) => Hal::Belirsiz(format!("{m} İşlemciyi yorduğunu hiç görmedim.")),
                    (h, _) => h,
                };
            }
            let yeni: CpuOkuma =
                s.iter().filter(|s| s.ad == t.ad).filter_map(|s| Some((s.pid, o.surec_cpu(s.pid)?))).collect();
            if yeni.is_empty() {
                // Kapaniyor ya da okunamiyor: dusuk yuk sayilmaz.
                self.son = None;
                return Hal::Suruyor;
            }
            let fark = cpu_farki(&self.okuma, &yeni);
            self.okuma = yeni;
            gecen.map(|g| fark as f64 / 1e7 / g.as_secs_f64().max(0.1))
        } else {
            let Some(yeni) = o.toplam_cpu() else { return Hal::Suruyor };
            let eski = self.toplam.replace(yeni);
            eski.filter(|e| yeni.1 > e.1).map(|e| yeni.0.saturating_sub(e.0) as f64 / (yeni.1 - e.1) as f64)
        };
        self.son = Some(simdi);
        let Some(yuk) = yuk.filter(|_| gecen.is_some_and(|g| g < KOPUKLUK)) else {
            (self.yuksek, self.dusuk) = (None, None);
            return Hal::Suruyor;
        };
        let (ust, alt) = if self.takip.is_some() { PROGRAM_ESIK } else { TOPLAM_ESIK };
        if yuk >= ust {
            self.yukseldi |= doldu(&mut self.yuksek, simdi, YUKSEK_SURE);
        } else {
            self.yuksek = None;
        }
        if yuk >= alt || !self.yukseldi {
            self.dusuk = None;
        } else if doldu(&mut self.dusuk, simdi, DUSUK_SURE) {
            let kim = self.takip.as_ref().map_or("Bilgisayar".into(), |t| t.ad.clone());
            return Hal::Tamam(format!("{kim} bir dakikadır işlemciyi yormuyor; işi bitmiş görünüyor."));
        }
        Hal::Suruyor
    }
}

struct Dosya {
    yol: PathBuf,
    bas: Duration,
    /// Baslangictaki hali; degismedikce beklenen dosya sayilmaz.
    ilk: Option<Damga>,
    degisti: bool,
    son: Option<Damga>,
    sabit: Option<Duration>,
    yok: Option<Duration>,
    /// Son yoklama ani; ara uzadiysa bilgisayar uyumustur.
    son_an: Duration,
}

impl Dosya {
    fn yeni(o: &dyn Ortam, yol: PathBuf) -> Self {
        let ilk = o.dosya(&yol);
        let degisti = ilk.is_some() && o.yazan_var(&yol);
        let bas = o.simdi();
        Dosya { yol, bas, ilk, degisti, son: None, sabit: None, yok: None, son_an: bas }
    }

    fn yokla(&mut self, o: &dyn Ortam) -> Hal {
        let simdi = o.simdi();
        if simdi.saturating_sub(std::mem::replace(&mut self.son_an, simdi)) >= KOPUKLUK {
            (self.sabit, self.yok) = (None, None);
        }
        let Some(d) = o.dosya(&self.yol) else {
            if self.ilk.take().is_some() && !self.degisti {
                // Eski surum silindi, yenisi bekleniyor.
                self.son = None;
            }
            return if self.son.is_some() && doldu(&mut self.yok, simdi, DOSYA_PAY) {
                Hal::Belirsiz(format!("Dosya oluştu ama sonra silindi ya da taşındı ({}).", self.yol.display()))
            } else {
                Hal::Suruyor
            };
        };
        self.yok = None;
        self.degisti |= self.ilk != Some(d);
        if self.son != Some(d) {
            (self.son, self.sabit) = (Some(d), Some(simdi));
        }
        if !self.degisti {
            return if simdi.saturating_sub(self.bas) >= DOSYA_DEGISMEDI {
                Hal::Belirsiz(format!("Dosya zaten vardı ve iki dakikadır değişmiyor ({}).", self.yol.display()))
            } else {
                Hal::Suruyor
            };
        }
        if d.0 > 0 && doldu(&mut self.sabit, simdi, DOSYA_SABIT) && !o.yazan_var(&self.yol) {
            return Hal::Tamam(format!("Dosya hazır ({}).", self.yol.display()));
        }
        Hal::Suruyor
    }
}

enum Izle {
    Indirme(Indirme),
    Program(Program),
    Islemci(Islemci),
    Dosya(Dosya),
}

impl Izle {
    fn yokla(&mut self, o: &dyn Ortam) -> Hal {
        match self {
            Izle::Indirme(x) => x.yokla(o),
            Izle::Program(x) => x.yokla(o),
            Izle::Islemci(x) => x.yokla(o),
            Izle::Dosya(x) => x.yokla(o),
        }
    }

    fn aralik(&self) -> Duration {
        if matches!(self, Izle::Indirme(_)) { sn(1) } else { YOKLAMA }
    }
}

/// Yazilan ada uyan calisan program.
fn program_bul(o: &dyn Ortam, ad: &str) -> Result<String, String> {
    let s = o.surecler().ok_or("Çalışan programlar okunamadı.")?;
    let adlar: HashSet<String> = s.into_iter().filter(|s| s.pid > 4).map(|s| s.ad).collect();
    let govde = |a: &str| fold(a.strip_suffix(".exe").unwrap_or(a)).replace(' ', "");
    let ara = ad.replace(' ', "");
    if let Some(a) = adlar.iter().find(|a| govde(a) == ara) {
        return Ok(a.clone());
    }
    let mut aday: Vec<&String> = adlar.iter().filter(|a| ara.chars().count() >= 3 && govde(a).contains(&ara)).collect();
    aday.sort();
    match aday.as_slice() {
        [] => Err(format!("`{ad}` şu anda çalışmıyor; Görev Yöneticisi'ndeki adıyla dene.")),
        [a] => Ok(a.to_string()),
        c => Err(format!(
            "`{ad}` birden çok programa uyuyor, hangisi: {}",
            c.iter().take(6).map(|a| format!("`{a}`")).collect::<Vec<_>>().join(", ")
        )),
    }
}

/// Render yapan program: islemciyi yoruyorsa ondeki, degilse en cok yoran. (ad, cekirdek)
fn render_bul(o: &dyn Ortam) -> Result<(String, f64), String> {
    const ARKA: &[&str] = &[
        "system", "registry", "memory compression", "svchost.exe", "dwm.exe", "csrss.exe", "msmpeng.exe",
        "audiodg.exe", "searchindexer.exe", "explorer.exe", "tiworker.exe", "ajan.exe", "lsass.exe",
        "wmiprvse.exe", "taskmgr.exe",
    ];
    let s = o.surecler().ok_or("Çalışan programlar okunamadı.")?;
    let on = o.on_pid().and_then(|p| s.iter().find(|s| s.pid == p)).map(|s| s.ad.clone());
    let kendi = std::process::id();
    let mut gruplar: HashMap<&str, CpuOkuma> = HashMap::new();
    for s in s.iter().filter(|s| s.pid != kendi && !ARKA.contains(&s.ad.as_str())) {
        if let Some(c) = o.surec_cpu(s.pid) {
            gruplar.entry(&s.ad).or_default().insert(s.pid, c);
        }
    }
    let bas = o.simdi();
    o.uyu(sn(1));
    let gecen = o.simdi().saturating_sub(bas).as_secs_f64().max(0.1);
    let yuk: Vec<(&str, f64)> = gruplar
        .iter()
        .map(|(ad, eski)| {
            let yeni = eski.keys().filter_map(|p| Some((*p, o.surec_cpu(*p)?))).collect();
            (*ad, cpu_farki(eski, &yeni) as f64 / 1e7 / gecen)
        })
        .filter(|(_, y)| *y >= PROGRAM_ESIK.0)
        .collect();
    yuk.iter()
        .find(|(ad, _)| on.as_deref() == Some(*ad))
        .or_else(|| yuk.iter().max_by(|a, b| a.1.total_cmp(&b.1)))
        .map(|(ad, y)| (ad.to_string(), *y))
        .ok_or_else(|| {
            "Şu an işlemciyi yoran bir program görmüyorum. Render başlayınca yeniden yaz ya da programı belirt: \
             `/bekle program blender kapanınca`, `/bekle dosya \"C:\\Videolar\\son.mp4\" oluşunca`."
                .into()
        })
}

/// Izleyiciyi kurar; ikinci deger neyin beklendigini anlatir.
fn hazirla(o: &dyn Ortam, k: Kosul) -> Result<(Izle, String), String> {
    Ok(match k {
        Kosul::Indirme => {
            let i = Indirme::yeni(o)?;
            let ad = match i.aktif.len() {
                0 => "indirme (süren indirme görmüyorum, başlamasını 2 dakika beklerim)".into(),
                n => format!("süren {n} indirme"),
            };
            (Izle::Indirme(i), ad)
        }
        Kosul::Program(adlar) => {
            let mut exe: Vec<String> = Vec::new();
            for a in &adlar {
                let e = program_bul(o, a)?;
                if !exe.contains(&e) {
                    exe.push(e);
                }
            }
            let adlar = exe.join(", ");
            let kalan = exe.into_iter().map(|e| Takip::yeni(o, e)).collect();
            (Izle::Program(Program { kalan, belirsiz: None, adlar: adlar.clone() }), format!("{adlar} kapanması"))
        }
        Kosul::Islemci(None) => (
            Izle::Islemci(Islemci::yeni(None, false)),
            "bilgisayarın işlemci yükü (önce %25'i geçip sonra bir dakika %10'un altında kalması)".into(),
        ),
        Kosul::Islemci(Some(ad)) => {
            let e = program_bul(o, &ad)?;
            let okunabilir = o
                .surecler()
                .is_some_and(|l| l.iter().any(|s| s.ad == e && o.surec_cpu(s.pid).is_some()));
            if !okunabilir {
                return Err(format!("`{e}` yönetici yetkisiyle çalışıyor olabilir; işlemci yükü okunamadı."));
            }
            let t = Takip::yeni(o, e.clone());
            (Izle::Islemci(Islemci::yeni(Some(t), false)), format!("{e} işi (önce işlemciyi yorup sonra bir dakika durulması)"))
        }
        Kosul::Render => {
            let (e, yuk) = render_bul(o)?;
            let t = Takip::yeni(o, e.clone());
            (
                Izle::Islemci(Islemci::yeni(Some(t), true)),
                format!("{e} işi (şu an yaklaşık {yuk:.1} çekirdek kullanıyor; başka programsa iptal edip adını yaz)"),
            )
        }
        Kosul::Dosya(yol) => {
            if yol.is_dir() {
                return Err(format!("Bu bir klasör, dosya yolu yaz: {}", yol.display()));
            }
            let d = Dosya::yeni(o, yol);
            let ek = if d.ilk.is_some() { " (dosya zaten var; değişmesini bekliyorum)" } else { "" };
            let ad = format!("{}{ek}", d.yol.display());
            (Izle::Dosya(d), ad)
        }
    })
}

// ---------------------------------------------------------------------------
// Beklemeler
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum Asama {
    Izliyor,
    /// Kosulu tamam; oteki beklemelerin bitmesini bekliyor.
    Sirada,
    /// Oteki bekleme belirsiz bittigi icin eylem iptal edildi.
    Engellendi,
    Sayiyor,
}

struct Kayit {
    no: usize,
    tanim: String,
    eylem: Eylem,
    asama: Asama,
    /// Izlerken baska bir uyutma/kapatma beklemesi belirsiz bitti: kosul tamamlaninca eylem yapilmaz.
    engelli: bool,
    iptal: Arc<AtomicBool>,
}

type Liste = Arc<Mutex<Vec<Kayit>>>;

/// Bir beklemenin is parcaciginda tuttugu her sey; birakilinca listeden cikar.
struct Is {
    ortam: Arc<dyn Ortam>,
    liste: Liste,
    iptal: Arc<AtomicBool>,
    eylem: Eylem,
    bildir: Bildir,
}

impl Drop for Is {
    fn drop(&mut self) {
        kilit(&self.liste).retain(|k| !Arc::ptr_eq(&k.iptal, &self.iptal));
    }
}

impl Is {
    fn iptal_mi(&self) -> bool {
        self.iptal.load(Ordering::SeqCst)
    }

    fn siradakileri_engelle(&self) {
        let mut l = kilit(&self.liste);
        for k in l.iter_mut() {
            if Arc::ptr_eq(&k.iptal, &self.iptal) {
                continue;
            }
            match k.asama {
                Asama::Sirada => k.asama = Asama::Engellendi,
                // Hangisi once biterse bitsin sonuc ayni olsun.
                Asama::Izliyor => k.engelli |= self.eylem != Eylem::Haber,
                _ => {}
            }
        }
    }

    fn calis(self, mut izle: Izle) {
        let bas = self.ortam.simdi();
        let ileti = loop {
            if self.iptal_mi() {
                return;
            }
            match izle.yokla(&*self.ortam) {
                Hal::Tamam(m) => break m,
                Hal::Belirsiz(m) => {
                    self.siradakileri_engelle();
                    return (self.bildir)(&format!("{m}{}", self.eylem.olumsuz()));
                }
                Hal::Suruyor => {}
            }
            if self.ortam.simdi().saturating_sub(bas) >= EN_UZUN {
                self.siradakileri_engelle();
                return (self.bildir)(&format!("12 saat doldu, beklemeyi bıraktım.{}", self.eylem.olumsuz()));
            }
            self.ortam.uyu(izle.aralik());
        };
        // Surec tutamaclari geri sayim boyunca acik kalmasin.
        drop(izle);
        if self.eylem == Eylem::Haber {
            return (self.bildir)(&ileti);
        }
        // Geri sayarken yeni bekleme kurulduysa yeniden siraya girilir.
        while self.sira_bekle(&ileti, bas) && self.geri_say(&ileti) {}
    }

    /// Baska bekleme surerken uyutmak/kapatmak onun isini yarida keser. false: is burada bitti.
    fn sira_bekle(&self, ileti: &str, bas: Duration) -> bool {
        let mut soylendi = false;
        loop {
            if self.iptal_mi() {
                return false;
            }
            {
                let mut l = kilit(&self.liste);
                if l.iter().any(|k| Arc::ptr_eq(&k.iptal, &self.iptal) && (k.engelli || k.asama == Asama::Engellendi)) {
                    drop(l);
                    (self.bildir)(&format!("{ileti} Öteki bekleme tamamlanamadı.{}", self.eylem.olumsuz()));
                    return false;
                }
                let var = |a| l.iter().any(|k| k.asama == a && !Arc::ptr_eq(&k.iptal, &self.iptal));
                let (sayan, izleyen) = (var(Asama::Sayiyor), var(Asama::Izliyor));
                let kapat_sirada = self.eylem == Eylem::Uyut
                    && l.iter().any(|k| !Arc::ptr_eq(&k.iptal, &self.iptal) && k.asama == Asama::Sirada && k.eylem == Eylem::Kapat);
                if sayan {
                    drop(l);
                    (self.bildir)(ileti);
                    return false;
                }
                if let Some(k) = l.iter_mut().find(|k| Arc::ptr_eq(&k.iptal, &self.iptal)) {
                    k.asama = if izleyen || kapat_sirada { Asama::Sirada } else { Asama::Sayiyor };
                }
                if !izleyen && !kapat_sirada {
                    return true;
                }
            }
            if !soylendi {
                soylendi = true;
                (self.bildir)(&format!("{ileti} Öteki beklemeler sürüyor; onlar da bitince {}.", self.eylem.gelecek()));
            }
            if self.ortam.simdi().saturating_sub(bas) >= EN_UZUN {
                self.siradakileri_engelle();
                (self.bildir)(&format!("12 saat doldu, beklemeyi bıraktım.{}", self.eylem.olumsuz()));
                return false;
            }
            self.ortam.uyu(YOKLAMA);
        }
    }

    /// `true`: sayarken yeni bir bekleme kuruldu, eylem onun bitmesini beklemeli.
    fn geri_say(&self, ileti: &str) -> bool {
        let o = self.ortam.clone();
        let vazgec = |neden: &str| {
            (self.bildir)(&format!("{neden}{}", self.eylem.olumsuz()));
            false
        };
        let izleyen_var = |l: &[Kayit]| l.iter().any(|k| k.asama == Asama::Izliyor);
        let bas = o.simdi();
        (self.bildir)(&format!(
            "{ileti} 60 saniye sonra {}. Vazgeçmek için `/bekle iptal` yaz ya da fareyi oynat.",
            self.eylem.gelecek()
        ));
        let mut son = bas;
        loop {
            if self.iptal_mi() {
                return false;
            }
            if izleyen_var(&kilit(&self.liste)) {
                return true;
            }
            let simdi = o.simdi();
            let gecen = simdi.saturating_sub(bas);
            if simdi.saturating_sub(son) >= KOPUKLUK {
                return vazgec("Geri sayım yarıda kaldı (bilgisayar uyumuş).");
            }
            son = simdi;
            match o.bosta() {
                Some(b) if b + Duration::from_millis(500) >= gecen => {}
                Some(_) => return vazgec("Bilgisayarı kullandığın için vazgeçtim."),
                None => return vazgec("Bilgisayarın kullanılıp kullanılmadığı okunamadı."),
            }
            if gecen >= GERI_SAYIM {
                break;
            }
            o.uyu(sn(1));
        }
        {
            // `iptal` da ayni kilidi alir: ya burada gorulur ya da artik bekleme bulamaz.
            let mut l = kilit(&self.liste);
            if self.iptal_mi() {
                return false;
            }
            if izleyen_var(&l) {
                return true;
            }
            l.retain(|k| !Arc::ptr_eq(&k.iptal, &self.iptal));
        }
        if let Err(e) = o.eylem(self.eylem) {
            (self.bildir)(&format!("{ileti} Ama {} başarısız: {e}", if self.eylem == Eylem::Uyut { "uyutma" } else { "kapatma" }));
        }
        false
    }
}

struct Ic {
    ortam: Arc<dyn Ortam>,
    liste: Liste,
}

impl Drop for Ic {
    fn drop(&mut self) {
        // Is parcaciklari en gec iki saniyede bir bakar.
        for k in kilit(&self.liste).iter() {
            k.iptal.store(true, Ordering::SeqCst);
        }
    }
}

/// Kopyalari ayni beklemeleri gosterir; sonuncusu birakilinca hepsi iptal olur.
#[derive(Clone)]
pub struct Bekle {
    ic: Arc<Ic>,
}

impl Default for Bekle {
    fn default() -> Self {
        Self::yeni()
    }
}

impl Bekle {
    pub fn yeni() -> Self {
        Self::ortamla(Arc::new(gercek::Gercek::yeni()))
    }

    fn ortamla(ortam: Arc<dyn Ortam>) -> Self {
        Bekle { ic: Arc::new(Ic { ortam, liste: Liste::default() }) }
    }

    /// `/bekle` sonrasindaki metin. `bildir` sonuclar icin arka plandan cagrilir.
    /// "render" program secmek icin ~1 sn olcum yapar.
    pub fn komut_isle(&self, arg: &str, bildir: Bildir) -> String {
        let f = fold(arg);
        match f.split_whitespace().collect::<Vec<_>>().as_slice() {
            [] | ["liste" | "listele"] => return self.listele(),
            ["iptal"] => return self.iptal(None),
            ["iptal", no] => {
                return match no.trim_start_matches('#').parse() {
                    Ok(n) => self.iptal(Some(n)),
                    Err(_) => "Bekleme numarasını yaz: `/bekle iptal 1`.".into(),
                }
            }
            _ => {}
        }
        self.ekle(arg, bildir).unwrap_or_else(|e| e)
    }

    fn ekle(&self, arg: &str, bildir: Bildir) -> Result<String, String> {
        let dolu = || format!("En çok {EN_COK} bekleme olabilir. Birini kaldır: `/bekle iptal 1`.");
        let (kosul, eylem) = coz(arg)?;
        if kilit(&self.ic.liste).len() >= EN_COK {
            return Err(dolu());
        }
        let (izle, tanim) = hazirla(&*self.ic.ortam, kosul)?;
        if eylem != Eylem::Haber {
            if let Izle::Program(ref p) = izle {
                if let Some(t) = p.kalan.iter().find(|t| !t.kokler.is_empty() && t.kokler.values().all(Option::is_none)) {
                    return Err(format!("`{}` yönetici yetkisiyle çalışıyor olabilir; kapanış durumu okunamadı.", t.ad));
                }
            }
        }
        let is = Is {
            ortam: self.ic.ortam.clone(),
            liste: self.ic.liste.clone(),
            iptal: Arc::default(),
            eylem,
            bildir,
        };
        let no = {
            let mut l = kilit(&self.ic.liste);
            let no = (1..=EN_COK).find(|n| l.iter().all(|k| k.no != *n));
            if let Some(no) = no {
                l.push(Kayit { no, tanim: tanim.clone(), eylem, asama: Asama::Izliyor, engelli: false, iptal: is.iptal.clone() });
            }
            no
        };
        let no = no.ok_or_else(dolu)?;
        std::thread::Builder::new()
            .name("bekle".into())
            .spawn(move || is.calis(izle))
            .map_err(|e| format!("Bekleme başlatılamadı: {e}"))?;
        let ek = if eylem == Eylem::Haber { "" } else { ". Önce 60 saniye geri sayarım, bilgisayar kullanılıyorsa yapmam" };
        Ok(format!("#{no} Beklenen: {tanim}. Olunca {}{ek}. Vazgeçmek için `/bekle iptal {no}`.", eylem.gelecek()))
    }

    fn listele(&self) -> String {
        let l = kilit(&self.ic.liste);
        if l.is_empty() {
            return format!("Bekleyen bir şey yok.\n{ORNEK}");
        }
        let satir = |k: &Kayit| {
            let hal = match k.asama {
                Asama::Izliyor => "",
                Asama::Sirada => " (oldu; öteki beklemeler sürüyor)",
                Asama::Engellendi => " (durdu; öteki bekleme belirsiz bitti)",
                Asama::Sayiyor => " (geri sayım sürüyor)",
            };
            format!("#{} {} → {}{hal}", k.no, k.tanim, k.eylem.gelecek())
        };
        l.iter().map(satir).collect::<Vec<_>>().join("\n")
    }

    /// `no` verilmezse hepsi.
    pub fn iptal(&self, no: Option<usize>) -> String {
        let mut giden = Vec::new();
        kilit(&self.ic.liste).retain(|k| {
            let git = no.is_none_or(|n| n == k.no);
            if git {
                k.iptal.store(true, Ordering::SeqCst);
                giden.push(format!("#{}", k.no));
            }
            !git
        });
        match (giden.is_empty(), no) {
            (false, _) => format!("İptal edildi: {}.", giden.join(", ")),
            (true, Some(n)) => format!("#{n} numaralı bekleme yok."),
            (true, None) => "İptal edilecek bekleme yok.".into(),
        }
    }
}

// ---------------------------------------------------------------------------
// Gercek ortam
// ---------------------------------------------------------------------------

fn damga(m: &std::fs::Metadata) -> Damga {
    let t = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
    (m.len(), t.map_or(0, |t| t.as_nanos() as u64))
}

fn klasor_oku(klasor: &Path) -> Option<Vec<(String, Damga)>> {
    let oku = |g: std::fs::DirEntry| {
        let ad = g.file_name().into_string().ok()?;
        // Klasor kaydi yazilan dosyanin boyunu gec gosterir; yarimlar dosyanin kendisinden okunur.
        let m = if yarim_mi(&ad) { std::fs::metadata(g.path()) } else { g.metadata() }.ok()?;
        m.is_file().then(|| (ad, damga(&m)))
    };
    Some(std::fs::read_dir(klasor).ok()?.flatten().filter_map(oku).collect())
}

pub use gercek::kullanici_bosta;

#[cfg(windows)]
mod gercek {
    use super::*;
    use std::os::windows::fs::OpenOptionsExt;
    use std::time::Instant;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{
        CloseHandle, GetLastError, ERROR_NOT_ALL_ASSIGNED, FILETIME, HANDLE, LUID, STILL_ACTIVE,
    };
    use windows::Win32::Security::{
        AdjustTokenPrivileges, LookupPrivilegeValueW, LUID_AND_ATTRIBUTES, SE_PRIVILEGE_ENABLED, SE_SHUTDOWN_NAME,
        TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
    };
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
    };
    use windows::Win32::System::Power::SetSuspendState;
    use windows::Win32::System::Shutdown::{
        ExitWindowsEx, EWX_POWEROFF, SHTDN_REASON_FLAG_PLANNED, SHTDN_REASON_MAJOR_OTHER, SHTDN_REASON_MINOR_OTHER,
    };
    use windows::Win32::System::SystemInformation::GetTickCount;
    use windows::Win32::System::Threading::{
        GetCurrentProcess, GetExitCodeProcess, GetProcessTimes, GetSystemTimes, OpenProcess, OpenProcessToken,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    use windows::Win32::UI::Shell::{FOLDERID_Downloads, SHGetKnownFolderPath, KF_FLAG_DEFAULT};
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

    pub fn kullanici_bosta() -> Option<Duration> {
        let mut b = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
        unsafe { GetLastInputInfo(&mut b) }.as_bool().then(|| {
            let fark = unsafe { GetTickCount() }.wrapping_sub(b.dwTime);
            if (fark as i32) < 0 { Duration::ZERO } else { Duration::from_millis(fark as u64) }
        })
    }

    struct Tutamac(HANDLE);
    // Surec tutamaci her is parcacigindan kullanilabilir.
    unsafe impl Send for Tutamac {}
    impl Drop for Tutamac {
        fn drop(&mut self) {
            let _ = unsafe { CloseHandle(self.0) };
        }
    }
    impl Tutamac {
        fn surec(pid: u32) -> Option<Self> {
            unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok().map(Tutamac)
        }

        fn kod(&self) -> Option<u32> {
            let mut k = 0;
            unsafe { GetExitCodeProcess(self.0, &mut k) }.ok()?;
            (k != STILL_ACTIVE.0 as u32).then_some(k)
        }
    }

    fn u(t: FILETIME) -> u64 {
        (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64
    }

    pub(super) struct Gercek(Instant);

    impl Gercek {
        pub(super) fn yeni() -> Self {
            Gercek(Instant::now())
        }
    }

    /// Uyutma ve kapatma SeShutdownPrivilege ister; jetonda vardir ama kapali gelir.
    fn kapatma_yetkisi() -> Result<(), String> {
        let h = |e: windows::core::Error| format!("yetki alınamadı: {}", e.message());
        unsafe {
            let mut j = HANDLE::default();
            OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut j).map_err(h)?;
            let j = Tutamac(j);
            let mut luid = LUID::default();
            LookupPrivilegeValueW(PCWSTR::null(), SE_SHUTDOWN_NAME, &mut luid).map_err(h)?;
            let y = TOKEN_PRIVILEGES {
                PrivilegeCount: 1,
                Privileges: [LUID_AND_ATTRIBUTES { Luid: luid, Attributes: SE_PRIVILEGE_ENABLED }],
            };
            AdjustTokenPrivileges(j.0, false, Some(&y), 0, None, None).map_err(h)?;
            // Yetki verilmese de basari doner; asil sonuc buradadir.
            if GetLastError() == ERROR_NOT_ALL_ASSIGNED {
                return Err("bu hesabın bilgisayarı kapatma yetkisi yok".into());
            }
        }
        Ok(())
    }

    impl Ortam for Gercek {
        fn simdi(&self) -> Duration {
            self.0.elapsed()
        }

        fn uyu(&self, sure: Duration) {
            std::thread::sleep(sure);
        }

        fn indirilenler(&self) -> Option<PathBuf> {
            unsafe {
                let p = SHGetKnownFolderPath(&FOLDERID_Downloads, KF_FLAG_DEFAULT, None).ok()?;
                let s = p.to_string().ok();
                CoTaskMemFree(Some(p.0.cast()));
                s.map(PathBuf::from)
            }
        }

        fn dosyalar(&self, klasor: &Path) -> Option<Vec<(String, Damga)>> {
            klasor_oku(klasor)
        }

        fn dosya(&self, yol: &Path) -> Option<Damga> {
            std::fs::metadata(yol).ok().filter(|m| m.is_file()).map(|m| damga(&m))
        }

        fn yazan_var(&self, yol: &Path) -> bool {
            // Okuma ve silme paylasilir, yazma paylasilmaz: yazan varsa ERROR_SHARING_VIOLATION (32).
            // Tutamac hemen kapanir; silme paylasimi tarayicinin ad degistirmesine izin verir.
            let r = std::fs::OpenOptions::new().read(true).share_mode(1 | 4).open(yol);
            matches!(r, Err(e) if e.raw_os_error() == Some(32))
        }

        fn surecler(&self) -> Option<Vec<Surec>> {
            let mut v = Vec::with_capacity(400);
            unsafe {
                let s = Tutamac(CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?);
                let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
                let mut r = Process32FirstW(s.0, &mut e);
                while r.is_ok() {
                    let n = e.szExeFile.iter().position(|c| *c == 0).unwrap_or(e.szExeFile.len());
                    let ad = String::from_utf16_lossy(&e.szExeFile[..n]).to_lowercase();
                    v.push(Surec { pid: e.th32ProcessID, ust: e.th32ParentProcessID, ad });
                    r = Process32NextW(s.0, &mut e);
                }
            }
            (!v.is_empty()).then_some(v)
        }

        fn surec_cpu(&self, pid: u32) -> Option<(u64, u64)> {
            let p = Tutamac::surec(pid)?;
            let [mut bas, mut son, mut cekirdek, mut kullanici] = [FILETIME::default(); 4];
            unsafe { GetProcessTimes(p.0, &mut bas, &mut son, &mut cekirdek, &mut kullanici) }.ok()?;
            Some((u(bas), u(cekirdek) + u(kullanici)))
        }

        fn cikis(&self, pid: u32) -> Option<Cikis> {
            let t = Tutamac::surec(pid)?;
            Some(Box::new(move || t.kod()))
        }

        fn toplam_cpu(&self) -> Option<(u64, u64)> {
            let [mut bos, mut cekirdek, mut kullanici] = [FILETIME::default(); 3];
            unsafe { GetSystemTimes(Some(&mut bos), Some(&mut cekirdek), Some(&mut kullanici)) }.ok()?;
            // Cekirdek suresi bos zamani da icerir.
            let toplam = u(cekirdek) + u(kullanici);
            Some((toplam.saturating_sub(u(bos)), toplam))
        }

        fn on_pid(&self) -> Option<u32> {
            let mut p = 0;
            unsafe { GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut p)) };
            (p != 0).then_some(p)
        }

        fn bosta(&self) -> Option<Duration> {
            kullanici_bosta()
        }

        fn eylem(&self, e: Eylem) -> Result<(), String> {
            if cfg!(test) {
                panic!("testte gercek {e:?}");
            }
            if e == Eylem::Haber {
                return Ok(());
            }
            kapatma_yetkisi()?;
            let h = |e: windows::core::Error| e.message();
            if e == Eylem::Uyut {
                return if unsafe { SetSuspendState(false, false, false) }.as_bool() {
                    Ok(())
                } else {
                    Err(h(windows::core::Error::from_win32()))
                };
            }
            // EWX_FORCE yok: kaydedilmemis is varsa Windows sorar, kapanis bekler.
            let neden = SHTDN_REASON_MAJOR_OTHER | SHTDN_REASON_MINOR_OTHER | SHTDN_REASON_FLAG_PLANNED;
            unsafe { ExitWindowsEx(EWX_POWEROFF, neden) }.map_err(h)
        }
    }
}

#[cfg(not(windows))]
mod gercek {
    use super::*;

    pub fn kullanici_bosta() -> Option<Duration> {
        None
    }
    use std::time::Instant;

    /// Surec, islemci ve uyutma yalniz Windows'ta var; dosya ve indirme her yerde izlenir.
    pub(super) struct Gercek(Instant);

    impl Gercek {
        pub(super) fn yeni() -> Self {
            Gercek(Instant::now())
        }
    }

    impl Ortam for Gercek {
        fn simdi(&self) -> Duration {
            self.0.elapsed()
        }
        fn uyu(&self, sure: Duration) {
            std::thread::sleep(sure);
        }
        fn indirilenler(&self) -> Option<PathBuf> {
            std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Downloads"))
        }
        fn dosyalar(&self, klasor: &Path) -> Option<Vec<(String, Damga)>> {
            klasor_oku(klasor)
        }
        fn dosya(&self, yol: &Path) -> Option<Damga> {
            std::fs::metadata(yol).ok().filter(|m| m.is_file()).map(|m| damga(&m))
        }
        fn yazan_var(&self, _: &Path) -> bool {
            false
        }
        fn surecler(&self) -> Option<Vec<Surec>> {
            None
        }
        fn surec_cpu(&self, _: u32) -> Option<(u64, u64)> {
            None
        }
        fn cikis(&self, _: u32) -> Option<Cikis> {
            None
        }
        fn toplam_cpu(&self) -> Option<(u64, u64)> {
            None
        }
        fn on_pid(&self) -> Option<u32> {
            None
        }
        fn bosta(&self) -> Option<Duration> {
            None
        }
        fn eylem(&self, _: Eylem) -> Result<(), String> {
            Err("yalnız Windows'ta var".into())
        }
    }
}

#[cfg(test)]
mod testler {
    use super::*;

    // --- sahte ortam: zaman yalniz `uyu` ile ilerler, her adimda senaryo calisir ---

    #[derive(Default)]
    struct Dunya {
        t: u64,
        dosya: HashMap<String, Damga>,
        yazilan: HashSet<String>,
        /// pid -> (ust, ad, cpu 100ns, saniyede harcanan cekirdek)
        surec: HashMap<u32, (u32, String, f64, f64)>,
        kod: Arc<Mutex<HashMap<u32, u32>>>,
        toplam: (f64, f64),
        toplam_yuk: f64,
        on: Option<u32>,
        son_girdi: Option<u64>,
        eylemler: Vec<Eylem>,
    }

    impl Dunya {
        fn surec_ekle(&mut self, pid: u32, ust: u32, ad: &str, yuk: f64) {
            self.surec.insert(pid, (ust, ad.into(), 0.0, yuk));
        }
        fn surec_bitir(&mut self, pid: u32, kod: u32) {
            self.surec.remove(&pid);
            kilit(&self.kod).insert(pid, kod);
        }
        fn yaz(&mut self, ad: &str, boy: u64) {
            let t = self.t;
            self.dosya.insert(ad.into(), (boy, t));
        }
    }

    type Senaryo = Box<dyn FnMut(&mut Dunya) + Send>;

    struct Sahte {
        d: Mutex<Dunya>,
        senaryo: Mutex<Senaryo>,
        gercek_uyku: bool,
    }

    impl Ortam for Sahte {
        fn simdi(&self) -> Duration {
            sn(kilit(&self.d).t)
        }
        fn uyu(&self, sure: Duration) {
            for _ in 0..sure.as_secs() {
                let mut d = kilit(&self.d);
                d.t += 1;
                let y = d.toplam_yuk;
                d.toplam.0 += y * 1e7;
                d.toplam.1 += 1e7;
                for s in d.surec.values_mut() {
                    s.2 += s.3 * 1e7;
                }
                (kilit(&self.senaryo))(&mut d);
            }
            if self.gercek_uyku {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        fn indirilenler(&self) -> Option<PathBuf> {
            Some("I".into())
        }
        fn dosyalar(&self, _: &Path) -> Option<Vec<(String, Damga)>> {
            Some(kilit(&self.d).dosya.clone().into_iter().collect())
        }
        fn dosya(&self, yol: &Path) -> Option<Damga> {
            kilit(&self.d).dosya.get(yol.file_name()?.to_str()?).copied()
        }
        fn yazan_var(&self, yol: &Path) -> bool {
            kilit(&self.d).yazilan.contains(yol.file_name().unwrap().to_str().unwrap())
        }
        fn surecler(&self) -> Option<Vec<Surec>> {
            Some(kilit(&self.d).surec.iter().map(|(p, s)| Surec { pid: *p, ust: s.0, ad: s.1.clone() }).collect())
        }
        fn surec_cpu(&self, pid: u32) -> Option<(u64, u64)> {
            kilit(&self.d).surec.get(&pid).map(|s| (1, s.2 as u64))
        }
        fn cikis(&self, pid: u32) -> Option<Cikis> {
            let k = kilit(&self.d).kod.clone();
            Some(Box::new(move || kilit(&k).get(&pid).copied()))
        }
        fn toplam_cpu(&self) -> Option<(u64, u64)> {
            let t = kilit(&self.d).toplam;
            Some((t.0 as u64, t.1 as u64))
        }
        fn on_pid(&self) -> Option<u32> {
            kilit(&self.d).on
        }
        fn bosta(&self) -> Option<Duration> {
            let d = kilit(&self.d);
            // Baslangicta kullanici cok once gitmis.
            Some(d.son_girdi.map_or(sn(d.t + 3600), |g| sn(d.t - g)))
        }
        fn eylem(&self, e: Eylem) -> Result<(), String> {
            kilit(&self.d).eylemler.push(e);
            Ok(())
        }
    }

    /// Komutu ayni is parcaciginda sonuna kadar calistirir: (bildirimler, eylemler, gecen sn).
    fn oynat(komut: &str, kur: impl FnOnce(&mut Dunya), senaryo: impl FnMut(&mut Dunya) + Send + 'static) -> (Vec<String>, Vec<Eylem>, u64) {
        let mut d = Dunya::default();
        kur(&mut d);
        let o = Arc::new(Sahte { d: Mutex::new(d), senaryo: Mutex::new(Box::new(senaryo)), gercek_uyku: false });
        let (kosul, eylem) = coz(komut).unwrap();
        let (izle, _) = hazirla(&*o, kosul).unwrap();
        let v = Arc::new(Mutex::new(Vec::new()));
        let v2 = v.clone();
        let is = Is {
            ortam: o.clone(),
            liste: Liste::default(),
            iptal: Arc::default(),
            eylem,
            bildir: Arc::new(move |s| kilit(&v2).push(s.to_string())),
        };
        kilit(&is.liste).push(Kayit { no: 1, tanim: String::new(), eylem, asama: Asama::Izliyor, engelli: false, iptal: is.iptal.clone() });
        is.calis(izle);
        let d = kilit(&o.d);
        let v = kilit(&v).clone();
        (v, d.eylemler.clone(), d.t)
    }

    #[test]
    fn komutlar_cozulur() {
        use Eylem::*;
        let p = |a: &[&str]| Kosul::Program(a.iter().map(|s| s.to_string()).collect());
        for (s, k, e) in [
            ("indirme", Kosul::Indirme, Haber),
            ("İndirme bitince uyut", Kosul::Indirme, Uyut),
            ("indirmeler tamamlanınca bilgisayarı kapat.", Kosul::Indirme, Kapat),
            ("indirme tamam olunca bana haber ver", Kosul::Indirme, Haber),
            ("indirme haber ver", Kosul::Indirme, Haber),
            ("program opera", p(&["opera"]), Haber),
            ("program Opera.exe kapanınca kapat", p(&["opera"]), Kapat),
            ("opera, chrome ve league of legends kapanınca haber ver ve uyut", p(&["opera", "chrome", "league of legends"]), Uyut),
            ("blender programı kapandığında", p(&["blender"]), Haber),
            ("işlemci düşünce uyut", Kosul::Islemci(None), Uyut),
            ("İŞLEMCİ Blender bitince", Kosul::Islemci(Some("blender".into())), Haber),
            ("render bitince uyut", Kosul::Render, Uyut),
            ("blender render'ı bitince kapat", Kosul::Islemci(Some("blender".into())), Kapat),
        ] {
            assert_eq!(coz(s), Ok((k, e)), "{s}");
        }
        #[cfg(windows)]
        assert_eq!(
            coz("dosya \"C:\\Işık Uyut\\Son Kapat.mp4\" oluşunca uyut"),
            Ok((Kosul::Dosya("C:\\Işık Uyut\\Son Kapat.mp4".into()), Uyut))
        );
    }

    #[test]
    fn belirsiz_komut_reddedilir() {
        for s in [
            "birşeyler olsun", "bitince uyut", "indirme bitince uyutma", "indirme bitince kapat uyut",
            "indirme bitince chrome'u kapat", "program opera kapat", "indirme uyut", "program", "program kapanınca",
            "dosya C:\\a.mp4 oluşunca", "dosya \"a.mp4\" oluşunca", "dosya \"C:\\a.mp4 oluşunca", "indirme kapanınca",
            "opera bitince", "indirme bitince bilgisayarı", "işlemci opera, chrome düşünce", "indirme olunca",
            "program \"C:\\a.exe\" kapanınca", "indirme bitince kapatma",
        ] {
            let e = coz(s).unwrap_err();
            assert!(e.contains("Örnekler"), "{s}: {e}");
        }
    }

    #[test]
    fn indirme_bitince_uyutur() {
        let (v, e, t) = oynat(
            "indirme bitince uyut",
            |d| {
                d.yaz("eski.zip", 5);
                d.yaz("bayat.iso.crdownload", 9);
            },
            |d| match d.t {
                10 => d.yaz("a1b2.tmp", 0),
                12 => {
                    d.dosya.remove("a1b2.tmp");
                    d.yaz("Unconfirmed 7.crdownload", 10);
                }
                20 => {
                    d.dosya.remove("Unconfirmed 7.crdownload");
                    d.yaz("film.mkv.crdownload", 500);
                }
                // Uzun sure hic buyumese de surer.
                900 => {
                    d.dosya.remove("film.mkv.crdownload");
                    d.yaz("film.mkv", 1000);
                }
                _ => {}
            },
        );
        assert!(v[0].starts_with("İndirme bitti (film.mkv). 60 saniye"), "{v:?}");
        assert_eq!(e, [Eylem::Uyut]);
        assert!((960..970).contains(&t), "{t}");
    }

    #[test]
    fn suren_eski_indirme_ve_firefox() {
        // Baslangicta tarayicinin acik tuttugu dosya, buyumese de surer.
        let (v, _, _) = oynat(
            "indirme",
            |d| {
                d.yaz("x7Yz.zip.part", 50);
                d.yazilan.insert("x7Yz.zip.part".into());
                d.yaz("oyun.zip", 0);
            },
            |d| {
                if d.t == 300 {
                    d.dosya.remove("x7Yz.zip.part");
                    d.yaz("oyun.zip", 700);
                }
            },
        );
        assert_eq!(v, ["İndirme bitti (oyun.zip)."]);
    }

    #[test]
    fn iptal_edilen_indirme_kapatmaz() {
        let (v, e, _) = oynat("indirme bitince kapat", |_| {}, |d| match d.t {
            5 => d.yaz("film.mkv.crdownload", 10),
            // Ilgisiz dosya indirmenin sonucu sayilmaz.
            30 => d.yaz("odev.docx", 10),
            40 => drop(d.dosya.remove("film.mkv.crdownload")),
            _ => {}
        });
        assert!(v.len() == 1 && v[0].contains("iptal edilmiş") && v[0].contains("kapatmadım"), "{v:?}");
        assert!(e.is_empty());
    }

    #[test]
    fn baslamayan_indirme_ve_tmp_artigi() {
        let (v, e, t) = oynat("indirme bitince uyut", |d| d.yaz("bayat.crdownload", 9), |d| match d.t {
            20 => d.yaz("not.tmp", 3),
            25 => drop(d.dosya.remove("not.tmp")),
            _ => {}
        });
        assert!(v.len() == 1 && v[0].contains("görmedim") && v[0].contains("uyutmadım"), "{v:?}");
        assert!(e.is_empty() && (119..=122).contains(&t));
        // Yerinde kalan .tmp asil indirmenin bitisini engellemez.
        let (v, _, t) = oynat("indirme", |_| {}, |d| match d.t {
            5 => {
                d.yaz("artik.tmp", 3);
                d.yaz("a.zip.crdownload", 3);
            }
            30 => {
                d.dosya.remove("a.zip.crdownload");
                d.yaz("a.zip", 9);
            }
            _ => {}
        });
        assert!(v == ["İndirme bitti (a.zip)."] && t < 80, "{v:?} {t}");
    }

    #[test]
    fn program_kapaninca() {
        let kur = |d: &mut Dunya| {
            d.surec_ekle(10, 1, "opera.exe", 0.1);
            d.surec_ekle(11, 10, "opera.exe", 0.1);
        };
        // Cocugun kodu onemsiz; ara verip yeniden baslamasi kapanis degil.
        let (v, e, t) = oynat("program opera kapanınca kapat", kur, |d| match d.t {
            20 => {
                d.surec_bitir(10, 0);
                d.surec_bitir(11, 1);
            }
            23 => d.surec_ekle(20, 1, "opera.exe", 0.1),
            24 => d.surec_ekle(21, 20, "opera.exe", 0.1),
            50 => d.surec_bitir(20, 0),
            53 => d.surec_bitir(21, 1),
            _ => {}
        });
        assert!(v[0].starts_with("opera.exe kapandı."), "{v:?}");
        assert!(e == [Eylem::Kapat] && t > 110, "{t}");
        let (v, e, _) = oynat("opera kapanınca kapat", kur, |d| {
            if d.t == 20 {
                d.surec_bitir(10, 0xC000_0005);
                d.surec_bitir(11, 0);
            }
        });
        assert!(v.len() == 1 && v[0].contains("0xC0000005") && v[0].contains("kapatmadım"), "{v:?}");
        assert!(e.is_empty());
    }

    #[test]
    fn program_adi_eslesir() {
        let o = Sahte { d: Mutex::default(), senaryo: Mutex::new(Box::new(|_| {})), gercek_uyku: false };
        for (i, a) in ["adobe premiere pro.exe", "blender.exe", "blender-launcher.exe", "steam.exe", "steamwebhelper.exe"].iter().enumerate() {
            kilit(&o.d).surec_ekle(100 + i as u32, 1, a, 0.0);
        }
        assert_eq!(program_bul(&o, "blender").unwrap(), "blender.exe");
        assert_eq!(program_bul(&o, "premiere").unwrap(), "adobe premiere pro.exe");
        assert!(program_bul(&o, "ste").unwrap_err().contains("steamwebhelper"));
        assert!(program_bul(&o, "word").unwrap_err().contains("çalışmıyor"));
    }

    #[test]
    fn islemci_once_yukselmeli() {
        // 200. sn'ye kadar bosta: bitti sayilmaz. Sonra render, arada 30 sn'lik dusus, sonra son.
        let (v, e, t) = oynat("işlemci blender bitince uyut", |d| d.surec_ekle(9, 1, "blender.exe", 0.02), |d| {
            let yuk = match d.t {
                200..=399 => 7.5,
                430..=599 => 1.0,
                _ => 0.02,
            };
            d.surec.get_mut(&9).unwrap().3 = yuk;
        });
        assert!(v[0].contains("blender.exe bir dakikadır"), "{v:?}");
        assert!(e == [Eylem::Uyut] && (720..=728).contains(&t), "{t}");
        let (v, _, t) = oynat("işlemci düşünce", |_| {}, |d| d.toplam_yuk = if (50..100).contains(&d.t) { 0.9 } else { 0.03 });
        assert!(v.len() == 1 && (160..=166).contains(&t), "{t}");
    }

    #[test]
    fn render_en_cok_yorani_secer() {
        let o = Sahte { d: Mutex::default(), senaryo: Mutex::new(Box::new(|_| {})), gercek_uyku: false };
        assert!(render_bul(&o).unwrap_err().contains("görmüyorum"));
        {
            let mut d = kilit(&o.d);
            d.surec_ekle(9, 1, "blender.exe", 3.0);
            d.surec_ekle(10, 1, "ffmpeg.exe", 5.0);
            d.surec_ekle(11, 1, "msmpeng.exe", 9.0);
            d.surec_ekle(12, 1, "notepad.exe", 0.0);
            d.on = Some(12);
        }
        assert_eq!(render_bul(&o).unwrap().0, "ffmpeg.exe");
        kilit(&o.d).on = Some(9);
        assert_eq!(render_bul(&o).unwrap().0, "blender.exe");
        assert!(hazirla(&o, Kosul::Render).ok().unwrap().1.contains("blender.exe"));
        // Isi bitince kapanan arac basaridir, cokmesi degildir.
        let kur = |d: &mut Dunya| d.surec_ekle(10, 1, "ffmpeg.exe", 5.0);
        assert_eq!(oynat("render bitince uyut", kur, |d| if d.t == 40 { d.surec_bitir(10, 0) }).1, [Eylem::Uyut]);
        assert!(oynat("render bitince uyut", kur, |d| if d.t == 40 { d.surec_bitir(10, 1) }).1.is_empty());
    }

    #[cfg(windows)]
    #[test]
    fn dosya_olusunca() {
        let (v, _, t) = oynat("dosya \"C:\\v\\son.mp4\" oluşunca", |_| {}, |d| match d.t {
            50 => {
                d.yaz("son.mp4", 0);
                d.yazilan.insert("son.mp4".into());
            }
            60..=90 => {
                let b = d.t;
                d.yaz("son.mp4", b);
            }
            // Boy sabit ama yazan hala acik.
            200 => drop(d.yazilan.remove("son.mp4")),
            _ => {}
        });
        assert!(v == ["Dosya hazır (C:\\v\\son.mp4)."] && (200..=202).contains(&t), "{v:?} {t}");
        // Zaten var olan ve degismeyen dosya basari degildir.
        let (v, e, _) = oynat("dosya \"C:\\v\\son.mp4\" oluşunca kapat", |d| d.yaz("son.mp4", 5), |_| {});
        assert!(v[0].contains("zaten vardı") && e.is_empty(), "{v:?}");
        // Eskisi silinip yenisi yazilir.
        let (v, _, _) = oynat("dosya \"C:\\v\\son.mp4\" oluşunca", |d| d.yaz("son.mp4", 5), |d| match d.t {
            10 => drop(d.dosya.remove("son.mp4")),
            80 => d.yaz("son.mp4", 5),
            _ => {}
        });
        assert!(v[0].contains("hazır"), "{v:?}");
        let (v, e, _) = oynat("dosya \"C:\\v\\son.mp4\" oluşunca kapat", |_| {}, |d| match d.t {
            10 => d.yaz("son.mp4", 5),
            14 => drop(d.dosya.remove("son.mp4")),
            _ => {}
        });
        assert!(v[0].contains("silindi") && e.is_empty(), "{v:?}");
    }

    #[test]
    fn kullanilan_bilgisayar_uyutulmaz() {
        let kur = |d: &mut Dunya| d.surec_ekle(10, 1, "opera.exe", 0.1);
        let (v, e, t) = oynat("opera kapanınca uyut", kur, |d| match d.t {
            20 => d.surec_bitir(10, 0),
            70 => d.son_girdi = Some(70),
            _ => {}
        });
        assert!(v.len() == 2 && v[1].contains("kullandığın") && e.is_empty() && t < 75, "{v:?}");
        // Bilgisayar geri sayimda uyuyup uyanirsa is yapilmaz.
        let (v, e, _) = oynat("opera kapanınca kapat", kur, |d| match d.t {
            20 => d.surec_bitir(10, 0),
            50 => d.t += 5000,
            _ => {}
        });
        assert!(v[1].contains("uyumuş") && e.is_empty(), "{v:?}");
    }

    #[test]
    fn on_iki_saatte_birakir() {
        let (v, e, _) = oynat("program opera kapanınca kapat", |d| d.surec_ekle(10, 1, "opera.exe", 0.1), |_| {});
        assert!(v[0].starts_with("12 saat") && e.is_empty());
    }

    fn canli_bekle(kur: impl FnOnce(&mut Dunya)) -> (Bekle, Arc<Sahte>, Bildir, Arc<Mutex<Vec<String>>>) {
        let mut d = Dunya::default();
        kur(&mut d);
        let o = Arc::new(Sahte { d: Mutex::new(d), senaryo: Mutex::new(Box::new(|_| {})), gercek_uyku: true });
        let v = Arc::new(Mutex::new(Vec::new()));
        let v2 = v.clone();
        (Bekle::ortamla(o.clone()), o, Arc::new(move |s: &str| kilit(&v2).push(s.to_string())), v)
    }

    fn bekle_ki(f: impl Fn() -> bool) {
        let b = std::time::Instant::now();
        while !f() {
            assert!(b.elapsed() < sn(20), "zaman asimi");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn liste_sinir_ve_iptal() {
        let (b, o, bildir, _) = canli_bekle(|d| d.surec_ekle(10, 1, "opera.exe", 0.1));
        assert!(b.komut_isle("", bildir.clone()).contains("Bekleyen bir şey yok"));
        assert!(b.komut_isle("saçma", bildir.clone()).contains("Örnekler"));
        for i in 1..=5 {
            assert!(b.komut_isle("program opera", bildir.clone()).starts_with(&format!("#{i} ")));
        }
        assert!(b.komut_isle("program opera", bildir.clone()).contains("En çok 5"));
        assert_eq!(b.komut_isle("iptal 2", bildir.clone()), "İptal edildi: #2.");
        assert_eq!(b.komut_isle("iptal 2", bildir.clone()), "#2 numaralı bekleme yok.");
        assert_eq!(b.komut_isle("Liste", bildir.clone()).lines().count(), 4);
        assert!(b.clone().komut_isle("opera kapanınca uyut", bildir.clone()).starts_with("#2 "));
        assert!(b.komut_isle("iptal", bildir.clone()).contains("#5"));
        assert!(b.komut_isle("iptal", bildir.clone()).contains("yok"));
        // Son kopya birakilinca is parcaciklari biter.
        b.komut_isle("program opera", bildir);
        drop(b);
        bekle_ki(|| Arc::strong_count(&o) == 1);
    }

    #[test]
    fn geri_sayimda_vazgecilir() {
        let (b, o, bildir, v) = canli_bekle(|d| d.surec_ekle(10, 1, "opera.exe", 0.1));
        b.komut_isle("opera kapanınca kapat", bildir.clone());
        kilit(&o.d).surec_bitir(10, 0);
        bekle_ki(|| kilit(&v).iter().any(|s| s.contains("60 saniye")));
        assert!(b.komut_isle("iptal", bildir).contains("#1"));
        drop(b);
        bekle_ki(|| Arc::strong_count(&o) == 1);
        assert!(kilit(&o.d).eylemler.is_empty());
    }

    #[test]
    fn eylem_oteki_beklemeyi_yarida_kesmez() {
        let (b, o, bildir, v) = canli_bekle(|d| {
            d.surec_ekle(10, 1, "opera.exe", 0.1);
            d.surec_ekle(20, 1, "blender.exe", 0.1);
        });
        b.komut_isle("opera kapanınca kapat", bildir.clone());
        b.komut_isle("blender kapanınca kapat", bildir.clone());
        kilit(&o.d).surec_bitir(10, 0);
        bekle_ki(|| kilit(&v).iter().any(|s| s.contains("Öteki beklemeler")));
        assert!(b.komut_isle("liste", bildir).contains("(oldu;"));
        assert!(kilit(&o.d).eylemler.is_empty());
        kilit(&o.d).surec_bitir(20, 0);
        bekle_ki(|| Arc::strong_count(&o) == 2);
        assert_eq!(kilit(&o.d).eylemler, [Eylem::Kapat], "tek kez kapatilir");
    }

    #[test]
    fn belirsiz_kardes_siradaki_kapatmayi_engeller() {
        let (b, o, bildir, v) = canli_bekle(|d| {
            d.surec_ekle(10, 1, "opera.exe", 0.1);
            d.surec_ekle(20, 1, "blender.exe", 0.1);
        });
        b.komut_isle("opera kapanınca kapat", bildir.clone());
        b.komut_isle("blender kapanınca kapat", bildir);
        kilit(&o.d).surec_bitir(10, 0);
        bekle_ki(|| kilit(&v).iter().any(|s| s.contains("Öteki beklemeler")));
        kilit(&o.d).surec_bitir(20, 0xC000_0005);
        bekle_ki(|| Arc::strong_count(&o) == 2);
        assert!(kilit(&o.d).eylemler.is_empty(), "kardes belirsiz bittiyse kapatilmamali");
        assert!(kilit(&v).iter().any(|s| s.contains("tamamlanamadı") && s.contains("kapatmadım")), "{:?}", *kilit(&v));
    }

    #[test]
    fn once_coken_kardes_izleyen_kapatmayi_da_engeller() {
        let (b, o, bildir, v) = canli_bekle(|d| {
            d.surec_ekle(10, 1, "opera.exe", 0.1);
            d.surec_ekle(20, 1, "blender.exe", 0.1);
        });
        b.komut_isle("opera kapanınca kapat", bildir.clone());
        b.komut_isle("blender kapanınca kapat", bildir);
        kilit(&o.d).surec_bitir(20, 0xC000_0005);
        bekle_ki(|| kilit(&v).iter().any(|s| s.contains("0xC0000005")));
        kilit(&o.d).surec_bitir(10, 0);
        bekle_ki(|| Arc::strong_count(&o) == 2);
        assert!(kilit(&o.d).eylemler.is_empty(), "{:?}", *kilit(&v));
    }

    #[test]
    fn geri_sayarken_kurulan_bekleme_beklenir() {
        let (b, o, bildir, v) = canli_bekle(|d| {
            d.surec_ekle(10, 1, "opera.exe", 0.1);
            d.surec_ekle(20, 1, "blender.exe", 0.1);
        });
        b.komut_isle("opera kapanınca kapat", bildir.clone());
        kilit(&o.d).surec_bitir(10, 0);
        bekle_ki(|| kilit(&v).iter().any(|s| s.contains("60 saniye")));
        b.komut_isle("blender kapanınca haber ver", bildir);
        bekle_ki(|| kilit(&v).iter().any(|s| s.contains("Öteki beklemeler")));
        assert!(kilit(&o.d).eylemler.is_empty());
        kilit(&o.d).surec_bitir(20, 0);
        bekle_ki(|| Arc::strong_count(&o) == 2);
        assert_eq!(kilit(&o.d).eylemler, [Eylem::Kapat]);
    }

    #[test]
    fn iki_indirmeden_biri_iptalse_kapatilmaz() {
        for (a, b) in [("x1.zip.part", "y2.zip.part"), ("a.zip.crdownload", "Unconfirmed 999.crdownload")] {
            let (v, e, _) = oynat("indirme bitince kapat", |_| {}, move |d| match d.t {
                5 => {
                    d.yaz(a, 10);
                    d.yaz(b, 10);
                }
                20 => {
                    d.dosya.remove(a);
                    d.yaz("a.zip", 50);
                }
                30 => drop(d.dosya.remove(b)),
                _ => {}
            });
            assert!(v.len() == 1 && v[0].contains("iptal edilmiş"), "{a} {v:?}");
            assert!(e.is_empty());
        }
        // Ikisi de biterse sorun yok; uzantisiz dosya da eslesir.
        let (_, e, _) = oynat("indirme bitince kapat", |_| {}, |d| match d.t {
            5 => ["x1.zip.part", "y2.zip.part", "z3.part"].iter().for_each(|a| d.yaz(a, 10)),
            20 => {
                d.dosya.clear();
                ["a.zip", "b.zip", "Makefile"].iter().for_each(|a| d.yaz(a, 50));
            }
            _ => {}
        });
        assert_eq!(e, [Eylem::Kapat]);
    }

    /// Uykudan uyaninca gecen sure "dosya degismiyor" sayilmaz.
    #[test]
    fn uyku_dosyayi_hazir_saydirmaz() {
        let o = Sahte { d: Mutex::default(), senaryo: Mutex::new(Box::new(|_| {})), gercek_uyku: false };
        let mut x = Dosya::yeni(&o, "a.mp4".into());
        kilit(&o.d).yaz("a.mp4", 5);
        assert_eq!(x.yokla(&o), Hal::Suruyor);
        kilit(&o.d).t += 600;
        assert_eq!(x.yokla(&o), Hal::Suruyor);
        for _ in 0..5 {
            kilit(&o.d).t += 2;
            x.yokla(&o);
        }
        assert!(matches!(x.yokla(&o), Hal::Tamam(_)));
    }

    #[test]
    fn net_cumlede_dusus_ve_olusum() {
        assert!(net_mi("işlemci düşünce uyut"));
        assert!(!net_mi("bunu düşününce üzülüyorum") && !net_mi("ahmet gelince haber ver"));
        assert!(!net_mi("ekran kapanınca uyut") && !net_mi("kapak kapanınca kapat") && net_mi("blender kapanınca uyut"));
    }

    #[test]
    fn cok_koklu_surecte_coken_kok_kaybolmaz() {
        let kur = |d: &mut Dunya| {
            d.surec_ekle(10, 1, "uyg.exe", 0.1);
            d.surec_ekle(20, 1, "uyg.exe", 0.1);
        };
        let (v, e, _) = oynat("uyg kapanınca kapat", kur, |d| match d.t {
            10 => d.surec_bitir(10, 0xC000_0005),
            30 => d.surec_bitir(20, 0),
            _ => {}
        });
        assert!(v.len() == 1 && v[0].contains("0xC0000005") && v[0].contains("kapatmadım"), "{v:?}");
        assert!(e.is_empty());
    }

    #[test]
    fn iptal_edilen_unconfirmed_eski_dosyayla_eslesmez() {
        let (v, e, _) = oynat("indirme bitince kapat", |_| {}, |d| match d.t {
            5 => d.yaz("Unconfirmed 123.crdownload", 10),
            10 => d.yaz("odev.docx", 50),
            20 => drop(d.dosya.remove("Unconfirmed 123.crdownload")),
            _ => {}
        });
        assert!(v.len() == 1 && v[0].contains("iptal edilmiş") && v[0].contains("kapatmadım"), "{v:?}");
        assert!(e.is_empty());
    }

    #[test]
    fn okunamayan_islemci_sureci_erken_hata_verir() {
        struct KorOrtam(Sahte);
        impl Ortam for KorOrtam {
            fn simdi(&self) -> Duration { self.0.simdi() }
            fn uyu(&self, s: Duration) { self.0.uyu(s) }
            fn indirilenler(&self) -> Option<PathBuf> { self.0.indirilenler() }
            fn dosyalar(&self, k: &Path) -> Option<Vec<(String, Damga)>> { self.0.dosyalar(k) }
            fn dosya(&self, y: &Path) -> Option<Damga> { self.0.dosya(y) }
            fn yazan_var(&self, y: &Path) -> bool { self.0.yazan_var(y) }
            fn surecler(&self) -> Option<Vec<Surec>> { self.0.surecler() }
            fn surec_cpu(&self, _: u32) -> Option<(u64, u64)> { None }
            fn cikis(&self, _: u32) -> Option<Cikis> { None }
            fn toplam_cpu(&self) -> Option<(u64, u64)> { self.0.toplam_cpu() }
            fn on_pid(&self) -> Option<u32> { self.0.on_pid() }
            fn bosta(&self) -> Option<Duration> { self.0.bosta() }
            fn eylem(&self, e: Eylem) -> Result<(), String> { self.0.eylem(e) }
        }
        let mut d = Dunya::default();
        d.surec_ekle(10, 1, "yetkili.exe", 1.0);
        let o = KorOrtam(Sahte { d: Mutex::new(d), senaryo: Mutex::new(Box::new(|_| {})), gercek_uyku: false });
        let err = hazirla(&o, Kosul::Islemci(Some("yetkili".into()))).err().unwrap();
        assert!(err.contains("yönetici"), "{err}");
    }

    /// Gercek Windows okumalari; hicbir eylem yapmaz.
    #[cfg(windows)]
    #[test]
    fn gercek_okumalar() {
        let g = gercek::Gercek::yeni();
        assert!(g.indirilenler().unwrap().is_absolute());
        let s = g.surecler().unwrap();
        let ben = std::process::id();
        assert!(s.iter().any(|s| s.pid == ben && s.ad.ends_with(".exe")));
        let a = g.surec_cpu(ben).unwrap();
        let t = std::time::Instant::now();
        while t.elapsed() < Duration::from_millis(100) {}
        let b = g.surec_cpu(ben).unwrap();
        assert!(a.0 == b.0 && b.1 > a.1);
        let (m, n) = g.toplam_cpu().unwrap();
        assert!(m > 0 && m < n);
        assert!(g.bosta().is_some());
        assert_eq!(g.cikis(ben).unwrap()(), None);

        // Kendi baslattigimiz surecin cikis kodu, surec bittikten sonra da okunur.
        let mut c = std::process::Command::new("cmd").args(["/c", "pause>nul & exit 3"]).stdin(std::process::Stdio::piped()).spawn().unwrap();
        let k = g.cikis(c.id()).unwrap();
        assert_eq!(k(), None);
        drop(c.stdin.take());
        c.wait().unwrap();
        assert_eq!(k(), Some(3));

        let yol = std::env::temp_dir().join(format!("ajan-bekle-{ben}.crdownload"));
        let mut f = std::fs::File::create(&yol).unwrap();
        std::io::Write::write_all(&mut f, b"abc").unwrap();
        assert!(g.yazan_var(&yol));
        assert_eq!(g.dosya(&yol).unwrap().0, 3);
        drop(f);
        assert!(!g.yazan_var(&yol));
        std::fs::remove_file(&yol).unwrap();
        assert!(!g.yazan_var(&yol) && g.dosya(&yol).is_none());
    }

    /// Gercek surec ve dosya izlenir; yalniz haber verilir.
    #[test]
    #[ignore]
    #[cfg(windows)]
    fn canli_program_ve_dosya() {
        let (tx, rx) = std::sync::mpsc::channel::<String>();
        let tx = Mutex::new(tx);
        let bildir: Bildir = Arc::new(move |s: &str| drop(tx.lock().unwrap().send(s.into())));
        let b = Bekle::yeni();
        let mut p = std::process::Command::new("ping").args(["-n", "5", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();
        println!("{}", b.komut_isle("program ping kapanınca haber ver", bildir.clone()));
        let y = std::env::temp_dir().join(format!("ajan-bekle-{}.bin", std::process::id()));
        println!("{}", b.komut_isle(&format!("dosya \"{}\" oluşunca", y.display()), bildir));
        println!("{}", b.komut_isle("liste", Arc::new(|_| {})));
        std::fs::write(&y, "x").unwrap();
        for _ in 0..2 {
            println!("BILDIRIM: {}", rx.recv_timeout(Duration::from_secs(30)).unwrap());
        }
        let _ = p.wait();
        let _ = std::fs::remove_file(y);
    }
}
