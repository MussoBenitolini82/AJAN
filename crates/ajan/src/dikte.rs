//! Dikte kipi: "yazmaya başla" ile "bitti" arasında söylenen, modele gitmeden öndeki yazı alanına yazılır.
//!
//! Uc is yan yana yurur: mikrofon hic durmadan dinler, cevirici parcalari yaziya doker, yazici sirayla
//! yazar. Biri yavaslarsa kuyruk uzar, soz kaybolmaz. Metin gecmise ve sure kaydina girmez.
use crate::mesaj::iptalli;
use crate::panolar::{self, PanoIcerigi};
use guvenlik::fold;
use motor::{ActOptions, Engine, Observation, ObserveOptions, StepStatus};
use ortak::{Action, Desktop, Element, ElementAct, Elements, Error, GuardState, Mode, Rect, Risk, RiskContext, StopToken, WindowInfo};
use ses::kayit::{Anlik, Ayar, Denetim};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const DURUM: &str = "Yazıyorum — bitince 'bitti' de";
const HZ: usize = 16_000;
const CERCEVE: usize = HZ / 50;
/// Bu kadar ses gelmezse dikte kendiliginden kapanir.
const SESSIZLIK: Duration = Duration::from_secs(60);
/// Kayit bellekte buyumesin: bu sureden sonraki ilk sessizlikte yenilenir.
const YENILE: Duration = Duration::from_secs(8 * 60);
const EN_UZUN: Duration = Duration::from_secs(12 * 60);
/// Biriken ses bu boya gelince duraksama kisa da olsa yaziya cevrilir.
const GRUP_BOYU: usize = 12 * HZ;
/// Duraksamadan (400 ms) sonra bu kadar sessiz tik (~100 ms) daha gecince soz bitmis sayilir.
const SESSIZ_TIK: u32 = 5;
/// Sondaki komut ("bitti", "yeni satır") bundan uzun surmez.
const KOMUT_BOYU: usize = HZ * 22 / 10;
/// Kapanirken hedefe donulmesi en cok bu kadar beklenir; sonra yazilamayan metin gosterilir.
const KAPANIS: Duration = Duration::from_secs(3);
/// Odak pencereler arasinda gecerken bir an bos gorunur; hemen "başka yere geçtin" denmez.
const GECIS_PAYI: Duration = Duration::from_millis(400);
/// Tek yazmada gidecek en uzun metin: motor daha uzununu boler, yarida kalan yer bilinemez.
const PARCA: usize = 400;
const SILME_SINIRI: usize = 400;

// ---- Sozler ----

fn soz(metin: &str) -> String {
    let f = fold(metin);
    let mut v: Vec<&str> = f.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    while v.len() > 1 && matches!(v[0], "ajan" | "hadi" | "simdi" | "lutfen") {
        v.remove(0);
    }
    while v.len() > 1 && v[v.len() - 1] == "lutfen" {
        v.pop();
    }
    v.join(" ")
}

pub fn baslat_mi(metin: &str) -> bool {
    if metin.trim_start().starts_with('/') {
        return fold(metin.trim()) == "/dikte";
    }
    matches!(
        soz(metin).as_str(),
        "yazmaya basla" | "yazmaya baslar misin" | "yazmaya baslayalim" | "dikteye basla" | "dikteye baslar misin" | "dikteye baslayalim"
            | "dikteyi baslat" | "dikte baslat" | "dikteyi ac" | "dikte ac" | "dikte modunu ac" | "dikte kipini ac" | "dikteye gec"
            | "soylediklerimi yaz" | "soylediklerimi yazmaya basla" | "soyledigimi yaz" | "konustuklarimi yaz"
    )
}

/// Acikca dikteyi bitiren soz; cumlenin arkasindan gelse de anlami tektir.
fn acik_bitis(metin: &str) -> bool {
    matches!(
        soz(metin).as_str(),
        "yazmayi bitir" | "dikteyi bitir" | "yazmayi birak" | "dikteyi birak" | "yazmayi durdur" | "dikteyi durdur" | "dikteyi kapat"
            | "yazmayi kes" | "dikte bitti" | "yazma bitti" | "dikte bitir" | "dikte kapat"
    )
}

pub fn bitir_mi(metin: &str) -> bool {
    acik_bitis(metin) || soz(metin) == "bitti"
}

#[derive(Debug, Clone, PartialEq)]
enum Oge {
    Metin(String),
    Satir,
    Sil,
    /// Hedefte degilken duyulan "buraya yaz". Kullanici aslinda hedefteyse metindir.
    Buraya(String),
}

fn satir_sozu(s: &str) -> Option<usize> {
    match soz(s).as_str() {
        "yeni satir" | "alt satir" | "alt satira gec" | "yeni satira gec" | "satir basi" => Some(1),
        "yeni paragraf" | "paragraf basi" | "yeni paragrafa gec" => Some(2),
        _ => None,
    }
}

fn silme_sozu(s: &str) -> bool {
    matches!(soz(s).as_str(), "son cumleyi sil" | "son cumleyi geri al" | "son yazdigini sil" | "son soyledigimi sil")
}

fn cumle_sonu(s: &str) -> bool {
    s.trim_end().ends_with(['.', '!', '?', '…'])
}

/// "3.5" ve "Dr. Ada" bolunmez.
fn cumleler(metin: &str) -> Vec<String> {
    const KISALTMA: [&str; 12] = ["dr", "prof", "doc", "av", "vb", "vs", "orn", "no", "sn", "bkz", "yrd", "tel"];
    let mut v: Vec<String> = vec![];
    let mut suren = String::new();
    for w in metin.split_whitespace() {
        if !suren.is_empty() {
            suren.push(' ');
        }
        suren.push_str(w);
        let govde = fold(w.trim_end_matches(['.', '!', '?', '…', '"', '”']));
        let noktali = w.ends_with('.') && !w.ends_with("..");
        let kisa = noktali && (KISALTMA.contains(&govde.as_str()) || !govde.is_empty() && govde.chars().all(|c| c.is_ascii_digit()));
        if cumle_sonu(w.trim_end_matches(['"', '”'])) && !kisa {
            v.push(std::mem::take(&mut suren));
        }
    }
    if !suren.is_empty() {
        v.push(suren);
    }
    v
}

fn buyuk_basla(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some('i') => format!("İ{}", c.as_str()),
        Some(k) => k.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

/// Yaziya dokulen metni yazilacaklara ayirir. Komut ancak tek basina cumle ya da virgulle ayrilmis bas/son parcaysa komuttur.
fn ayir(metin: &str) -> Vec<Oge> {
    let mut v = vec![];
    for c in cumleler(metin) {
        if silme_sozu(&c) {
            v.push(Oge::Sil);
            continue;
        }
        let mut ic = c.as_str();
        while let Some((bas, kalan)) = ic.split_once(',') {
            let Some(n) = satir_sozu(bas) else { break };
            v.extend(vec![Oge::Satir; n]);
            ic = kalan.trim_start();
        }
        if let Some(n) = satir_sozu(ic) {
            v.extend(vec![Oge::Satir; n]);
            continue;
        }
        let mut sonda = 0;
        let mut metin = ic.to_string();
        while let Some((govde, son)) = metin.rsplit_once(',') {
            let Some(n) = satir_sozu(son) else { break };
            sonda += n;
            let nokta = son.trim_end().chars().last().filter(|c| matches!(c, '.' | '!' | '?' | '…')).unwrap_or('.');
            metin = format!("{}{nokta}", govde.trim_end());
        }
        if ic.len() != c.len() {
            metin = buyuk_basla(&metin);
        }
        v.push(Oge::Metin(metin));
        v.extend(vec![Oge::Satir; sonda]);
    }
    v
}

#[derive(Debug, PartialEq)]
enum Komut {
    Bitir,
    Dur,
    /// "Buraya yaz": yalniz yazici hedefi beklerken komuttur, yoksa metindir.
    Buraya(String),
    Ogeler(Vec<Oge>),
}

fn komut(metin: &str) -> Option<Komut> {
    if bitir_mi(metin) {
        return Some(Komut::Bitir);
    }
    if crate::sesli::dur_komutu_mu(metin) {
        return Some(Komut::Dur);
    }
    if matches!(soz(metin).as_str(), "buraya yaz" | "burada devam et" | "buradan devam et") {
        return Some(Komut::Buraya(metin.trim().into()));
    }
    let v = ayir(metin);
    (!v.is_empty() && v.iter().all(|o| !matches!(o, Oge::Metin(_)))).then_some(Komut::Ogeler(v))
}

// ---- Ses ----

#[derive(Debug, Clone, PartialEq)]
enum Son {
    Bitti,
    Sessizlik,
    Dur,
    Hata(String),
}

enum Kayit {
    Grup(Vec<Vec<f32>>),
    Son(Son),
}

/// Kayittan 400 ms'lik duraksamalarda gelen parcalari biriktirir. Parca zaten duraksamada kesilir:
/// yanlis olculen sessizlik en cok cumleyi ikiye ayirir, sozcugu bolmez.
#[derive(Default)]
struct Grup {
    parcalar: Vec<Vec<f32>>,
    boy: usize,
    verilen: usize,
    sessiz: u32,
    esik: f32,
}

impl Grup {
    fn anlik(&mut self, a: &Anlik) -> Option<Vec<Vec<f32>>> {
        if let Some(p) = a.parca {
            self.verilen += p.len();
            // Tek tikirtiyla kesilen sessizlik de parca olarak gelir.
            if soz_var(p, son_guc(p)) {
                self.boy += p.len();
                self.parcalar.push(p.to_vec());
            }
            (self.sessiz, self.esik) = (0, a.seviye + 0.12);
            return if self.boy >= GRUP_BOYU { self.al() } else { None };
        }
        self.sessiz = if a.seviye <= self.esik { self.sessiz + 1 } else { 0 };
        if self.sessiz >= SESSIZ_TIK { self.al() } else { None }
    }
    fn al(&mut self) -> Option<Vec<Vec<f32>>> {
        self.boy = 0;
        (!self.parcalar.is_empty()).then(|| std::mem::take(&mut self.parcalar))
    }
    /// Verilecek sey yok ve ses de gelmiyor: kayit simdi yenilenirse soz bolunmez.
    fn bosta(&self) -> bool {
        self.parcalar.is_empty() && self.sessiz >= SESSIZ_TIK
    }
    /// Kayit bitti: parca olarak verilmemis kuyruk, icinde soz varsa katilir. Duraksamadan sonra dugmeye
    /// basilinca kuyruk saf sessizliktir; Whisper ona cumle uydurur.
    fn bitir(&mut self, pcm: &[f32]) -> Option<Vec<Vec<f32>>> {
        let (on, kuyruk) = pcm.split_at(self.verilen.min(pcm.len()));
        // Verilen parca hep sessizlikle biter: kuyrugun olcusu odur. Hic duraksanmadiysa kuyruk sozun kendisidir.
        if !kuyruk.is_empty() && (on.is_empty() || soz_var(kuyruk, son_guc(on))) {
            self.parcalar.push(kuyruk.to_vec());
        }
        self.al()
    }
}

/// 20 ms'lik cercevelerin duzeyi. Ses ham gelir: olculer mutlak degil, ortam gurultusune goredir.
fn gucler(pcm: &[f32]) -> Vec<f32> {
    pcm.chunks(CERCEVE).map(|c| (c.iter().map(|x| x * x).sum::<f32>() / c.len() as f32).sqrt()).collect()
}

fn ortanca(mut g: Vec<f32>) -> f32 {
    g.sort_by(f32::total_cmp);
    g.get(g.len() / 2).copied().unwrap_or(0.0)
}

/// Sondaki 300 ms'nin duzeyi: duraksamada kesilen parcada ortam gurultusudur.
fn son_guc(pcm: &[f32]) -> f32 {
    ortanca(gucler(&pcm[pcm.len().saturating_sub(15 * CERCEVE)..]))
}

/// Gurultunun ustunde, tikirtidan uzun ses var mi? Sinir kaydin kendi esiginden de alcaktir: kisik soz
/// kaybolmasindansa gurultu cevrilsin.
fn soz_var(pcm: &[f32], sessizlik: f32) -> bool {
    let esik = (sessizlik * 1.6).max(2e-4);
    gucler(pcm).windows(10).any(|p| p.iter().filter(|g| **g > esik).count() >= 4)
}

/// Parcanin basindaki uzun sessizligi atar (Whisper sessizlige cumle uydurabilir); konusmanin 300 ms oncesi kalir.
fn bas_sessizligi_at(pcm: &[f32]) -> &[f32] {
    let guc = gucler(pcm);
    let tepe = guc.iter().copied().fold(0.0, f32::max);
    // Kisik seste gurultu tepenin %5'ini asar; esik bastaki gurultunun ustunde olmali.
    let gurultu = ortanca(guc.iter().take(50).copied().collect());
    let esik = (gurultu * 1.6).min(tepe * 0.3).max(tepe * 0.05);
    let ilk = guc.iter().position(|g| *g > esik).unwrap_or(0);
    if ilk < 50 { pcm } else { &pcm[(ilk - 15) * CERCEVE..] }
}

type Dinle<'a> = &'a (dyn Fn(&Ayar, &Denetim) -> Result<Option<Vec<f32>>, String> + Sync);
type Cevir<'a> = &'a (dyn Fn(&[f32], &AtomicBool) -> Result<String, String> + Sync);
type Bayrak<'a> = &'a (dyn Fn() -> bool + Sync);

pub struct Kulak<'a> {
    pub dinle: Dinle<'a>,
    pub cevir: Cevir<'a>,
    /// Mikrofon dugmesine yeniden basildi ya da "bitti" yazildi: kalan soz de yazilip bitirilir.
    pub bitir: Bayrak<'a>,
    /// Durduruldu: hemen birakilir.
    pub dur: Bayrak<'a>,
    pub goster: &'a (dyn Fn(Duration, f32) + Sync),
}

fn dinleyici(k: &Kulak, kes: &AtomicBool, tx: &Sender<Kayit>) {
    let ayar = Ayar { en_uzun: EN_UZUN, sessizlik: SESSIZLIK, baslama_bekle: SESSIZLIK, ..crate::ses_ayar::mikrofon_ayari() };
    let acilis = Instant::now();
    let son = loop {
        let (grup, bas) = (RefCell::new(Grup::default()), Instant::now());
        // Kayit kapanirken soz baslarsa `bosta` geri doner; karar unutulmasin.
        let yenilendi = std::cell::Cell::new(false);
        let yenile = || {
            yenilendi.set(yenilendi.get() || bas.elapsed() > YENILE && grup.borrow().bosta());
            yenilendi.get()
        };
        let sonuc = (k.dinle)(
            &ayar,
            &Denetim {
                bitir: &|| (k.bitir)() || yenile(),
                iptal: &|| kes.load(Ordering::SeqCst) || (k.dur)(),
                basili: &|| false,
                izle: &|a| {
                    (k.goster)(acilis.elapsed(), a.seviye);
                    if let Some(g) = grup.borrow_mut().anlik(&a) {
                        let _ = tx.send(Kayit::Grup(g));
                    }
                },
            },
        );
        if (k.dur)() || kes.load(Ordering::SeqCst) {
            break Son::Dur;
        }
        // Ses kartinin saati duvar saatinden biraz hizli olabilir.
        let yenilendi = yenile() || bas.elapsed() > EN_UZUN - Duration::from_secs(5);
        // Kayit bos ya da hatali bitse de o ana kadar verilmeyen parcalar yazilir.
        let (pcm, hata) = match sonuc {
            Ok(p) => (p.unwrap_or_default(), None),
            Err(h) => (vec![], Some(h)),
        };
        if let Some(g) = grup.borrow_mut().bitir(&pcm) {
            let _ = tx.send(Kayit::Grup(g));
        }
        match hata {
            Some(h) => break Son::Hata(h),
            None if (k.bitir)() => break Son::Bitti,
            None if yenilendi => {}
            None => break Son::Sessizlik,
        }
    };
    let _ = tx.send(Kayit::Son(son));
}

enum Gelen {
    Ogeler(Vec<Oge>),
    Buraya(String),
    Kayip,
    Son(Son),
}

fn cevirici(rx: Receiver<Kayit>, cevir: Cevir, kes: &AtomicBool, birak: &AtomicBool, tx: &Sender<Gelen>) {
    // Gecici hata (bellek dolu, model yukleniyor) sozu yutmasin.
    let yaz = |pcm: &[f32]| {
        let pcm = bas_sessizligi_at(pcm);
        cevir(pcm, birak).or_else(|_| if birak.load(Ordering::SeqCst) { Ok(String::new()) } else { cevir(pcm, birak) })
    };
    for k in rx {
        let parcalar = match k {
            Kayit::Grup(p) => p,
            Kayit::Son(s) => {
                let _ = tx.send(Gelen::Son(s));
                return;
            }
        };
        if birak.load(Ordering::SeqCst) {
            continue;
        }
        let son = match coz(&parcalar, &yaz) {
            Ok((v, k)) => {
                if !v.is_empty() {
                    let _ = tx.send(Gelen::Ogeler(v));
                }
                match k {
                    Some(Komut::Bitir) => Some(Son::Bitti),
                    Some(Komut::Dur) => Some(Son::Dur),
                    Some(Komut::Buraya(m)) => {
                        let _ = tx.send(Gelen::Buraya(m));
                        None
                    }
                    Some(Komut::Ogeler(o)) => {
                        let _ = tx.send(Gelen::Ogeler(o));
                        None
                    }
                    None => None,
                }
            }
            Err(_) => {
                let _ = tx.send(Gelen::Kayip);
                None
            }
        };
        if let Some(s) = son {
            kes.store(true, Ordering::SeqCst);
            let _ = tx.send(Gelen::Son(s));
            return;
        }
    }
}

/// Bir grubu yaziya cevirir: once yazilacaklar, sonra varsa sondaki komut.
fn coz(parcalar: &[Vec<f32>], yaz: &dyn Fn(&[f32]) -> Result<String, String>) -> Result<(Vec<Oge>, Option<Komut>), String> {
    if let Some((son, on)) = parcalar.split_last().filter(|(s, on)| !on.is_empty() && s.len() <= KOMUT_BOYU) {
        let m = yaz(son)?;
        if let Some(k) = komut(&m) {
            let bas = yaz(&on.concat())?;
            // "Film … bitti": kisa duraksamadan sonraki yalin "bitti", yarim cumlenin devamidir.
            if k != Komut::Bitir || bas.is_empty() || cumle_sonu(&bas) || acik_bitis(&m) {
                return Ok((ayir(&bas), Some(k)));
            }
        }
    }
    let m = yaz(&parcalar.concat())?;
    if let Some(k) = komut(&m) {
        return Ok((vec![], Some(k)));
    }
    let mut c = cumleler(&m);
    if c.last().is_some_and(|s| acik_bitis(s)) {
        c.pop();
        return Ok((ayir(&c.join(" ")), Some(Komut::Bitir)));
    }
    Ok((ayir(&m), None))
}

// ---- Yazma ----

#[derive(Debug, PartialEq)]
enum Yazim {
    Tamam,
    /// Hicbir sey yazilmadi, yeniden denenebilir.
    Sonra,
    /// Bastan bu kadar karakter yazildi.
    Kismen(usize),
    /// Yazildi mi bilinmiyor: yeniden yazmak metni ikiler.
    Belirsiz,
    Olmaz(String),
}

#[derive(Debug, PartialEq)]
enum Silme {
    Tamam,
    Olmadi(&'static str),
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Yer {
    /// Onde hala ayni pencere ve alan var.
    Burada,
    /// Kullanici Ctrl/Shift basili tutuyor ya da odak o an okunamadi: birazdan yeniden bakilir.
    Mesgul,
    Baska,
}

/// Sabitlenen yazi alani.
trait Hedef {
    fn yer(&self) -> Yer;
    fn ad(&self) -> String;
    fn yaz(&self, metin: &str) -> Yazim;
    /// false: tek satirlik kutu, yeni satir tusu formu gonderebilir.
    fn cok_satirli(&self) -> bool;
    fn satir(&self) -> Yazim;
    /// Imlecin hemen solundaki `metin`i siler; orada baska sey varsa dokunmaz.
    fn sil(&self, metin: &str) -> Silme;
    /// Yarida kalan silmeden secili metin kalmis olabilir mi? Yazilan onun yerine gecer.
    fn secim_acik(&self) -> bool;
    fn secimi_kapat(&self) -> bool;
    /// Alandaki yazi boslukla bitmiyor mu?
    fn bosluk_gerek(&self) -> bool;
    /// Simdi onde olan alani sabitler; yeni pencere icin izin ister.
    fn yeniden_sabitle(&self) -> Result<(), String>;
}

/// `tam` alana girecek metnin tamami, `kalan` henuz yazilmayan kismi.
struct Suren {
    tam: String,
    kalan: String,
    onceki_bosluk: bool,
}

#[derive(PartialEq, Debug)]
enum Adim {
    Bos,
    Yapti,
    Bekle,
    Olmaz(String),
}

struct Yazici<'a> {
    hedef: &'a dyn Hedef,
    say: &'a dyn Fn(&str),
    kuyruk: VecDeque<Oge>,
    suren: Option<Suren>,
    /// Yazilan cumleler ve her birinden onceki bosluk durumu; `son cümleyi sil` yalniz bunlara dokunur.
    yazilan: Vec<(String, bool)>,
    bosluk: bool,
    deneme: u32,
    /// Hedeften ayrilinan an; `bekliyor`: kullaniciya soylendi.
    ayrildi: Option<Instant>,
    bekliyor: bool,
    tek_satir_dendi: bool,
    yarim: Vec<String>,
    kayip: bool,
}

impl<'a> Yazici<'a> {
    fn yeni(hedef: &'a dyn Hedef, say: &'a dyn Fn(&str)) -> Self {
        Yazici {
            hedef,
            say,
            kuyruk: VecDeque::new(),
            suren: None,
            yazilan: vec![],
            bosluk: hedef.bosluk_gerek(),
            deneme: 0,
            ayrildi: None,
            bekliyor: false,
            tek_satir_dendi: false,
            yarim: vec![],
            kayip: false,
        }
    }

    fn al(&mut self, ogeler: Vec<Oge>) {
        for o in ogeler {
            if o != Oge::Sil {
                self.kuyruk.push_back(o);
                continue;
            }
            // Daha yazilmamis cumle dogrudan kuyruktan duser.
            while self.kuyruk.back() == Some(&Oge::Satir) {
                self.kuyruk.pop_back();
            }
            if matches!(self.kuyruk.back(), Some(Oge::Metin(_))) {
                self.kuyruk.pop_back();
            } else {
                self.kuyruk.push_back(o);
            }
        }
    }

    fn adim(&mut self) -> Adim {
        let is_yok = self.suren.is_none() && self.kuyruk.is_empty();
        if is_yok && !self.hedef.secim_acik() {
            return Adim::Bos;
        }
        let yer = self.hedef.yer();
        if yer != Yer::Burada {
            if yer == Yer::Baska {
                if let Some(i) = self.kuyruk.iter().position(|o| matches!(o, Oge::Buraya(_))) {
                    self.kuyruk.remove(i);
                    self.tasin();
                    return Adim::Yapti;
                }
            }
            let t = *self.ayrildi.get_or_insert_with(Instant::now);
            if yer == Yer::Baska && !is_yok && !self.bekliyor && t.elapsed() > GECIS_PAYI {
                self.bekliyor = true;
                (self.say)(&format!("Başka yere geçtin, yazmayı beklettim. “{}” içindeki yazı alanına dön ya da buradan sürmesi için “buraya yaz” de.", self.hedef.ad()));
            }
            return Adim::Bekle;
        }
        self.ayrildi = None;
        if std::mem::take(&mut self.bekliyor) {
            (self.say)(DURUM);
        }
        // Soz olmasa da kapatilir: kullanici elle yazinca secili cumle silinmesin.
        if self.hedef.secim_acik() && !self.hedef.secimi_kapat() {
            return self.yeniden();
        }
        if self.suren.is_none() {
            match self.kuyruk.pop_front() {
                Some(Oge::Metin(m) | Oge::Buraya(m)) => {
                    let tam = if self.bosluk { format!(" {m}") } else { m };
                    self.suren = Some(Suren { kalan: tam.clone(), tam, onceki_bosluk: self.bosluk });
                }
                Some(Oge::Satir) => return self.satir(),
                Some(Oge::Sil) => return self.sil(),
                None => return Adim::Bos,
            }
        }
        let Some(mut s) = self.suren.take() else { return Adim::Bos };
        let parca: String = s.kalan.chars().take(PARCA).collect();
        let giden = match self.hedef.yaz(&parca) {
            Yazim::Tamam => parca.len(),
            Yazim::Kismen(n) if n > 0 => parca.char_indices().nth(n).map_or(parca.len(), |x| x.0),
            Yazim::Belirsiz => {
                self.yarim.push(parca.trim().into());
                parca.len()
            }
            Yazim::Sonra | Yazim::Kismen(_) => {
                self.suren = Some(s);
                return self.yeniden();
            }
            Yazim::Olmaz(m) => {
                self.suren = Some(s);
                return Adim::Olmaz(m);
            }
        };
        self.deneme = 0;
        s.kalan.drain(..giden);
        if s.kalan.is_empty() {
            self.yazilan.push((s.tam, s.onceki_bosluk));
            self.bosluk = true;
        } else {
            self.suren = Some(s);
        }
        Adim::Yapti
    }

    fn yeniden(&mut self) -> Adim {
        self.deneme += 1;
        if self.deneme > 5 { Adim::Olmaz("Bu alana yazamadım.".into()) } else { Adim::Bekle }
    }

    fn satir(&mut self) -> Adim {
        if !self.hedef.cok_satirli() {
            if !std::mem::replace(&mut self.tek_satir_dendi, true) {
                (self.say)("Bu kutu tek satırlık; yeni satır yerine boşluk bırakıyorum.");
            }
            return Adim::Yapti;
        }
        match self.hedef.satir() {
            Yazim::Sonra => {
                self.kuyruk.push_front(Oge::Satir);
                return self.yeniden();
            }
            Yazim::Olmaz(m) => {
                self.kuyruk.push_front(Oge::Satir);
                return Adim::Olmaz(m);
            }
            Yazim::Tamam | Yazim::Kismen(_) | Yazim::Belirsiz => {}
        }
        self.deneme = 0;
        // Satir, onundeki cumleyle birlikte silinir.
        match self.yazilan.last_mut() {
            Some((m, _)) => m.push('\n'),
            None => self.yazilan.push(("\n".into(), self.bosluk)),
        }
        self.bosluk = false;
        Adim::Yapti
    }

    fn sil(&mut self) -> Adim {
        let Some((m, bosluk)) = self.yazilan.last() else {
            (self.say)("Silecek cümle yok; yalnız dikteyle yazdığımı silerim.");
            return Adim::Yapti;
        };
        match self.hedef.sil(m) {
            Silme::Tamam => {
                self.bosluk = *bosluk;
                self.yazilan.pop();
                (self.say)(DURUM);
            }
            Silme::Olmadi(neden) => (self.say)(neden),
        }
        Adim::Yapti
    }

    fn buraya(&mut self, metin: String) {
        // Hedefteyken metindir. Odak o an okunamiyorsa karar, nerede olundugu belli olunca verilir.
        let burada = self.hedef.yer() == Yer::Burada;
        self.al(vec![if burada { Oge::Metin(metin) } else { Oge::Buraya(metin) }]);
    }

    fn tasin(&mut self) {
        match self.hedef.yeniden_sabitle() {
            Ok(()) => {
                // Yarim cumlenin yalniz kalani yeni yere girer; silinebilecek olan da odur.
                if let Some(s) = self.suren.take() {
                    self.kuyruk.push_front(Oge::Metin(s.kalan.trim_start().into()));
                }
                self.yazilan.clear();
                self.bosluk = self.hedef.bosluk_gerek();
                (self.bekliyor, self.ayrildi, self.deneme) = (false, None, 0);
                (self.say)(DURUM);
            }
            Err(m) => {
                self.bekliyor = true;
                (self.say)(&m);
            }
        }
    }

    /// `kes`: yazilamiyor, mikrofon da birakilsin. `dur`: hemen cik.
    fn dongu(&mut self, rx: &Receiver<Gelen>, kes: &AtomicBool, dur: Bayrak) -> Son {
        let mut son: Option<(Son, Instant)> = None;
        let mut olmaz: Option<String> = None;
        let mut bekleme: Option<Instant> = None;
        loop {
            if dur() {
                return Son::Dur;
            }
            loop {
                match rx.try_recv() {
                    Ok(g) => self.gelen(g, &mut son),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        son.get_or_insert_with(|| (Son::Hata("Dinleme beklenmedik biçimde kapandı.".into()), Instant::now()));
                        break;
                    }
                }
            }
            if let Some((Son::Dur, _)) = son {
                return olmaz.map_or(Son::Dur, Son::Hata);
            }
            if let Some(m) = &olmaz {
                // Duyulup cevrilmekte olan soz de kaybolmasin: hepsi gelince cikilir.
                if son.is_some() {
                    return Son::Hata(m.clone());
                }
            } else {
                let a = self.adim();
                bekleme = if a == Adim::Bekle { bekleme.or_else(|| Some(Instant::now())) } else { None };
                match (a, &son) {
                    (Adim::Yapti, _) => continue,
                    (Adim::Bos, Some((s, _))) => return s.clone(),
                    (Adim::Bekle, Some((s, t))) if t.elapsed().min(bekleme.map_or(Duration::ZERO, |b| b.elapsed())) > KAPANIS => return s.clone(),
                    (Adim::Olmaz(m), _) => {
                        olmaz = Some(m);
                        kes.store(true, Ordering::SeqCst);
                        continue;
                    }
                    _ => {}
                }
            }
            match rx.recv_timeout(Duration::from_millis(60)) {
                Ok(g) => self.gelen(g, &mut son),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => std::thread::sleep(Duration::from_millis(60)),
            }
        }
    }

    fn gelen(&mut self, g: Gelen, son: &mut Option<(Son, Instant)>) {
        match g {
            Gelen::Ogeler(v) => self.al(v),
            Gelen::Buraya(m) => self.buraya(m),
            Gelen::Kayip => self.kayip = true,
            Gelen::Son(s) => {
                son.get_or_insert((s, Instant::now()));
            }
        }
    }

    /// Yazilamayan metin; satirlar korunur.
    fn kalan(&self) -> String {
        let mut o = self.suren.as_ref().map_or(String::new(), |s| s.kalan.trim_start().to_string());
        for x in &self.kuyruk {
            match x {
                Oge::Metin(m) | Oge::Buraya(m) => {
                    if !o.is_empty() && !o.ends_with('\n') {
                        o.push(' ');
                    }
                    o.push_str(m);
                }
                Oge::Satir => o.push('\n'),
                Oge::Sil => {}
            }
        }
        o.trim().to_string()
    }

    fn rapor(&self, son: &Son) -> String {
        let mut m = match son {
            Son::Bitti => "Dikte bitti.".to_string(),
            Son::Sessizlik => "Bir dakikadır ses gelmeyince dikteyi kapattım.".into(),
            Son::Dur => "Dikte durduruldu.".into(),
            Son::Hata(h) => format!("{h} Dikte kapandı."),
        };
        if self.kayip {
            m.push_str(" Bir bölüm yazıya çevrilemedi, eksik olabilir.");
        }
        for y in &self.yarim {
            m.push_str(&format!("\n\nŞurası eksik ya da yarım kalmış olabilir, bir bak: “{y}”"));
        }
        if self.hedef.secim_acik() {
            m.push_str("\n\nSon cümle seçili kalmış olabilir; yazmadan önce sağ ok tuşuna bas, yoksa silinir.");
        }
        let k = self.kalan();
        if !k.is_empty() {
            m.push_str(&format!("\n\nYazamadığım kısım kaybolmasın diye burada:\n{k}"));
        }
        m
    }
}

/// Dikteyi bastan sona yurutur; kullaniciya gosterilecek son sozu dondurur.
fn yurut(k: &Kulak, hedef: &dyn Hedef, say: &dyn Fn(&str)) -> String {
    // `kes` mikrofonu, `birak` ceviriyi de keser.
    let (kes, birak) = (AtomicBool::new(false), AtomicBool::new(false));
    let (ses_tx, ses_rx) = channel();
    let (tx, rx) = channel();
    let mut y = Yazici::yeni(hedef, say);
    say(DURUM);
    let son = std::thread::scope(|s| {
        // Yazici panikte de cikarsa obur isler beklemede kalmasin.
        struct Kapat<'a>(&'a AtomicBool, &'a AtomicBool);
        impl Drop for Kapat<'_> {
            fn drop(&mut self) {
                self.0.store(true, Ordering::SeqCst);
                self.1.store(true, Ordering::SeqCst);
            }
        }
        let _kapat = Kapat(&kes, &birak);
        let (kes, birak) = (&kes, &birak);
        s.spawn(move || dinleyici(k, kes, &ses_tx));
        s.spawn(move || cevirici(ses_rx, k.cevir, kes, birak, &tx));
        y.dongu(&rx, kes, k.dur)
    });
    y.rapor(&son)
}

// ---- Gercek pencere ----

thread_local! {
    static YAZIYOR: Cell<bool> = const { Cell::new(false) };
}

/// Bu is parcacigi su an dikte metni mi yaziyor? Izin basta alindi: siradan adim yeniden sorulmaz,
/// fareye dokunmak yazmayi duraklatmaz. Iki Esc her durumda durdurur.
pub fn yaziyor() -> bool {
    YAZIYOR.with(Cell::get)
}

struct Yazarken;
impl Yazarken {
    fn ac() -> Self {
        YAZIYOR.with(|y| y.set(true));
        Yazarken
    }
}
impl Drop for Yazarken {
    fn drop(&mut self) {
        YAZIYOR.with(|y| y.set(false));
    }
}

const YER_YOK: &str = "Önce yazılacak yere tıkla, sonra “yazmaya başla” de.";
const DUZENLEYICI: [&str; 7] = ["notepad.exe", "wordpad.exe", "winword.exe", "soffice.bin", "soffice.exe", "notepad++.exe", "onenote.exe"];

fn host(adres: &str) -> &str {
    let a = adres.split_once("://").map_or(adres, |x| x.1);
    let a = a.split(['/', '?', '#']).next().unwrap_or(a);
    let a = a.rsplit('@').next().unwrap_or(a);
    a.split(':').next().unwrap_or(a)
}

/// Bu alana dikte edilebilir mi? Emin olunamayan yere yazilmaz.
fn uygun(w: &WindowInfo, e: Option<&Element>, adres: Option<&str>) -> Result<(), String> {
    if w.pid == std::process::id() {
        return Err(YER_YOK.into());
    }
    if guvenlik::is_blocked_window(w) {
        return Err("Yönetici izniyle çalışan ya da korunan pencereye dikte yapamam.".into());
    }
    if guvenlik::is_banking_or_checkout(w) || adres.is_some_and(|a| guvenlik::is_banking_host(host(a))) {
        return Err("Banka ve ödeme sayfalarına dikte yapmam.".into());
    }
    let Some(e) = e else { return Err(YER_YOK.into()) };
    if e.password {
        return Err("Parola alanına dikte yapmam.".into());
    }
    // Yazilamayan sayfa ya da PDF'te odak da "document"tir; orada harfler kisayol olur.
    let yazilir = match e.role.as_str() {
        "field" | "combobox" => true,
        "document" => e.acts.contains(&ElementAct::SetValue) || DUZENLEYICI.contains(&w.exe.as_str()),
        _ => false,
    };
    if !yazilir || !e.enabled || e.runtime_id.is_empty() {
        return Err(YER_YOK.into());
    }
    let a = Action::Type { text: "a".into() };
    let ctx = RiskContext { mode: Mode::Drive, window: Some(w), element: None, focused: Some(e) };
    match guvenlik::assess(&a, &ctx) {
        Risk::Allow => Ok(()),
        Risk::Confirm(n) if guvenlik::siradan(&a, &ctx, &n) => Ok(()),
        Risk::Confirm(n) | Risk::Block(n) => Err(format!("Buraya dikte yapamam: {n}.")),
    }
}

fn harfler(s: &str) -> String {
    fold(s).chars().filter(|c| c.is_alphabetic()).collect()
}

fn kesisir(a: Rect, b: Rect) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}

fn uygulama(w: &WindowInfo) -> String {
    harfler(w.exe.split('.').next().unwrap_or_default())
}

/// Basligin okunmamis sayaci ve isareti atilmis hali: "(3) Grup 1" -> "grup 1". Obur rakamlar kalir; iki
/// sohbeti ("Grup 1", "Grup 2", telefon numaralari) yalniz onlar ayirabilir.
fn baslik(w: &WindowInfo) -> String {
    let sayac = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit() || c == '+');
    let f = fold(w.title.trim());
    let mut t = f.as_str();
    loop {
        t = t.trim_start_matches(['●', '•', '*', ' ']);
        let ic = t.strip_prefix('(').and_then(|k| k.split_once(')')).or_else(|| t.strip_prefix('[').and_then(|k| k.split_once(']')));
        match ic {
            Some((n, kalan)) if sayac(n) => t = kalan,
            _ => break,
        }
    }
    // "WhatsApp (3)" sayactir, "Grup (1)" ad olabilir.
    if let Some((bas, n)) = t.strip_suffix(')').and_then(|k| k.rsplit_once('(')) {
        if sayac(n) && harfler(bas) == uygulama(w) {
            t = bas;
        }
    }
    t.trim().to_string()
}

fn ayni_alan(w0: &WindowInfo, e0: &Element, w: &WindowInfo, e: &Element) -> bool {
    let sohbet = guvenlik::is_messaging(w0);
    (w.hwnd, w.pid, w.start_time) == (w0.hwnd, w0.pid, w0.start_time)
        && !e.password
        && e.role == e0.role
        // Belgenin adi sayfa basligidir, yazdikca degisir; sohbette kutunun adi kisiyi soyler.
        && (e.role == "document" && !sohbet || e.name == e0.name)
        && (!sohbet || baslik(w) == baslik(w0))
}

/// Kimligi degisen kutu ayni kutunun yeniden cizilmisi mi? Sekmeli duzenleyicide her sekme ayri belgedir ve
/// adlari ayni olabilir: belgede yalniz kimlik gecerli. Sohbette buna basligi okuyan `Pencere::yer` karar verir.
fn yeniden_cizilmis(w0: &WindowInfo, e0: &Element, w: &WindowInfo, e: &Element) -> bool {
    e.role != "document" && w.title == w0.title && !e.name.is_empty() && e.name == e0.name && kesisir(e.rect, e0.rect)
}

/// Kisi ya da kanal adi ustte sabit duran sohbet mi? Yapay zeka ve e-posta penceresinde en ustteki yazi
/// kayan icerik olabilir; orada kutu, baslik ve adres yeter.
fn kisi_sohbeti(w: &WindowInfo) -> bool {
    const ADLAR: [&str; 8] = ["whatsapp", "telegram", "signal", "messenger", "discord", "slack", "teams", "skype"];
    let ad = fold(&format!("{} {}", w.exe, w.title));
    guvenlik::is_messaging(w) && ad.split(|c: char| !c.is_alphanumeric()).any(|k| ADLAR.contains(&k))
}

/// Acik sohbetin adi: kutunun sutununda en ustteki yazi. Durum satiri ("çevrimiçi") ve balonlar onun altindadir.
/// None: okunamadi.
fn sohbet_adi(o: &Observation, kutu: &Element) -> Option<String> {
    let w = o.window.as_ref()?;
    let alt = (w.rect.y + w.rect.h / 4).min(kutu.rect.y);
    o.elements
        .iter()
        // Kutunun solunda ek ve ifade dugmeleri vardir; baslik onlarin hizasindan baslar.
        .filter(|e| e.role == "text" && e.rect.x >= kutu.rect.x - 150 && e.rect.center().1 < alt)
        .map(|e| (e, fold(e.name.trim())))
        // Kisa sayi okunmamis rozetidir; uzunu telefon numarasi.
        .filter(|(_, ad)| match harfler(ad) {
            h if h.is_empty() => ad.chars().filter(char::is_ascii_digit).count() >= 7,
            h => h != uygulama(w),
        })
        .min_by_key(|(e, _)| (e.rect.center().1, e.rect.x))
        .map(|x| x.1)
}

/// Yeni satirin tusu; `None`: tek satirlik kutu. Sohbette Enter gonderir, o yuzden hep Shift+Enter.
fn satir_tusu(w: &WindowInfo, e: &Element) -> Option<&'static str> {
    let ad = fold(&e.name);
    let soz: Vec<&str> = ad.split(|c: char| !c.is_alphanumeric()).filter(|k| !k.is_empty()).collect();
    if soz.iter().any(|k| matches!(*k, "ara" | "arama" | "aratin" | "search")) {
        return None;
    }
    if guvenlik::is_messaging(w) {
        // Konu, alici ve grup adi kutusunda Shift+Enter gonderebilir ya da onaylayabilir.
        const TEK: [&str; 16] = [
            "konu", "konusu", "subject", "kime", "alici", "alicilar", "recipients", "bilgi", "gizli", "ad", "adi", "isim", "name", "baslik",
            "basligi", "title",
        ];
        const MESAJ: [&str; 14] =
            ["mesaj", "message", "ileti", "yanit", "reply", "yaz", "write", "prompt", "sor", "ask", "sohbet", "chat", "govde", "body"];
        if soz.iter().any(|k| TEK.contains(k)) || matches!(ad.trim(), "to" | "cc" | "bcc") {
            return None;
        }
        let mesaj = soz.iter().any(|k| MESAJ.iter().any(|m| k.starts_with(m)));
        return (mesaj || e.role == "document" || e.rect.h >= 60).then_some("shift+enter");
    }
    if e.role == "document" && DUZENLEYICI.contains(&w.exe.as_str()) {
        return Some("enter");
    }
    // Kaydet penceresindeki ad kutusu, web formu: Shift+Enter de onaylayabilir.
    (e.role == "document" || e.role == "field" && e.rect.h >= 60).then_some("shift+enter")
}

/// "(12 karakter yazildi)"
fn yazilan_sayisi(m: &str) -> Option<usize> {
    m.split_once(" karakter yazildi")?.0.rsplit('(').next()?.parse().ok()
}

fn degistirici_basili() -> bool {
    #[cfg(windows)]
    {
        use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT};
        [VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT].iter().any(|t| unsafe { GetAsyncKeyState(t.0 as i32) } < 0)
    }
    #[cfg(not(windows))]
    false
}

/// `bas` Ctrl+C'ye basar; secili metni okuyup kullanicinin panosunu geri koyar.
fn panodan_oku(bas: &dyn Fn() -> bool) -> Result<String, &'static str> {
    let _sus = panolar::kaydetme();
    let ek = panolar::pano_ek_bicimler();
    let (onceki, gizli) = match panolar::pano_icerigi() {
        PanoIcerigi::Bos => (String::new(), false),
        PanoIcerigi::Metin { metin, gizli } => (metin, gizli),
        PanoIcerigi::Baska | PanoIcerigi::Okunamadi => {
            return Err("Panonda resim ya da dosya var; bozmamak için son cümleyi silmedim.");
        }
    };
    let sira = panolar::pano_sira_no();
    if !bas() {
        return Err(SILINMEDI);
    }
    if !crate::secili::pano_degisimini_bekle(sira, Duration::from_millis(400)) {
        // Yavas uygulamanin gec kopyasi kullanicinin panosunun ustunde kalmasin.
        if crate::secili::pano_degisimini_bekle(sira, Duration::from_millis(800)) {
            let _ = panolar::pano_geri_koy(&onceki, gizli, &ek);
        }
        return Err(SILINMEDI);
    }
    let yeni = match panolar::pano_icerigi() {
        PanoIcerigi::Metin { metin, .. } => metin,
        _ => String::new(),
    };
    let _ = panolar::pano_geri_koy(&onceki, gizli, &ek);
    Ok(yeni)
}

/// Supheli sohbet en cok bu siklikla yeniden okunur; ogeleri okumak yavastir.
const SOHBET_ARALIGI: Duration = Duration::from_millis(400);
const YARIDA: &str = "Araya girildi; son cümleyi silmedim.";
const SILINMEDI: &str = "Son yazdığım yerinde değil; yanlış yeri silmemek için dokunmadım.";

type Pano<'a> = Box<dyn Fn(&dyn Fn() -> bool) -> Result<String, &'static str> + 'a>;

struct Pencere<'a> {
    e: &'a Engine,
    stop: &'a StopToken,
    ogeler: Arc<dyn Elements>,
    masaustu: Arc<dyn Desktop>,
    sabit: RefCell<(WindowInfo, Element)>,
    /// Mesajlasma penceresinde sabitlenen sohbetin adi; kutunun adi her sohbette ayni olabilir.
    sohbet: RefCell<Option<String>>,
    /// Baska sohbete gecilmis olabilir: baslik yeniden dogrulanana dek yazilmaz. Deger son bakis ani.
    supheli: Cell<Option<Instant>>,
    /// Sayfa adresi en son bu baslik ve alandayken denetlendi.
    denetlenen: RefCell<(String, Vec<i32>)>,
    /// Alan bir web sayfasinda: adresi okunamazsa yazilmaz.
    web: Cell<bool>,
    /// Silmek icin secilen metin hala secili olabilir.
    secim: Cell<bool>,
    izin: &'a dyn Fn(&str) -> bool,
    izinliler: RefCell<Vec<(isize, u32, u64)>>,
    pano: Pano<'a>,
    tus_basili: fn() -> bool,
}

fn kimlik(w: &WindowInfo) -> (isize, u32, u64) {
    (w.hwnd, w.pid, w.start_time)
}

fn pencere_adi(w: &WindowInfo) -> String {
    let ad = if w.title.trim().is_empty() { &w.exe } else { &w.title };
    ad.chars().take(40).collect()
}

fn adres_oku(ogeler: &dyn Elements, w: &WindowInfo) -> Option<String> {
    ogeler.focused_document_url().ok().flatten().filter(|(h, _)| *h == w.hwnd).map(|x| x.1)
}

/// Ondeki yazi alani ve bir web sayfasinda olup olmadigi.
fn onde(ogeler: &dyn Elements, masaustu: &dyn Desktop) -> Result<(WindowInfo, Element, bool), String> {
    let w = masaustu.foreground().ok().flatten().ok_or(YER_YOK)?;
    // Kendi penceremizde oge okunmaz; engelli pencereye de hic bakilmaz.
    if w.pid == std::process::id() || guvenlik::is_blocked_window(&w) {
        uygun(&w, None, None)?;
    }
    let o = ogeler.focused().ok().flatten().filter(|o| !o.runtime_id.is_empty());
    let adres = adres_oku(ogeler, &w);
    uygun(&w, o.as_ref(), adres.as_deref())?;
    o.map(|o| (w, o, adres.is_some())).ok_or_else(|| YER_YOK.into())
}

/// Hicbir girdi gitmeden olusan hata `once`dir.
struct Hata {
    once: bool,
    e: Error,
}

impl<'a> Pencere<'a> {
    fn yeni(
        e: &'a Engine,
        stop: &'a StopToken,
        ogeler: Arc<dyn Elements>,
        masaustu: Arc<dyn Desktop>,
        izin: &'a dyn Fn(&str) -> bool,
    ) -> Result<Self, String> {
        let (w, o, web) = onde(&*ogeler, &*masaustu)?;
        let p = Pencere {
            e,
            stop,
            ogeler,
            masaustu,
            sohbet: RefCell::default(),
            supheli: Cell::default(),
            denetlenen: RefCell::new((w.title.clone(), o.runtime_id.clone())),
            web: Cell::new(web),
            secim: Cell::default(),
            izin,
            izinliler: RefCell::new(vec![kimlik(&w)]),
            sabit: RefCell::new((w, o)),
            pano: Box::new(panodan_oku),
            tus_basili: degistirici_basili,
        };
        let s = p.sabit.borrow().clone();
        *p.sohbet.borrow_mut() = p.acik_sohbet(&s.0, &s.1);
        Ok(p)
    }

    /// Simdi acik olan sohbetin adi; mesajlasma penceresi degilse bakilmaz.
    fn acik_sohbet(&self, w: &WindowInfo, kutu: &Element) -> Option<String> {
        if !kisi_sohbeti(w) {
            return None;
        }
        let o = self.e.observe(&ObserveOptions { image: false, ..Default::default() }).ok()?;
        (o.window.as_ref()?.hwnd == w.hwnd).then(|| sohbet_adi(&o, kutu)).flatten()
    }

    /// Yazmadan hemen onceki bakista sohbet hala ayni mi?
    fn sohbeti_denetle(&self, o: &Observation) -> Result<(), Error> {
        let s = self.sabit.borrow();
        if !kisi_sohbeti(&s.0) {
            return Ok(());
        }
        let simdi = sohbet_adi(o, &s.1);
        let mut sohbet = self.sohbet.borrow_mut();
        if sohbet.is_some() && *sohbet != simdi {
            self.supheli.set(Some(Instant::now()));
            return Err(Error::Stale("acik sohbet degisti".into()));
        }
        // Basta okunamadiysa kutu degismeden ilk okunan ad gecerlidir.
        *sohbet = simdi;
        Ok(())
    }

    /// Kutunun kimligi ya da sohbetin basligi degismisti: simdi yine ayni sohbet mi?
    fn sohbet_ayni(&self, w: &WindowInfo, kutu: &Element) -> bool {
        if self.supheli.get().is_some_and(|t| t.elapsed() < SOHBET_ARALIGI) {
            return false;
        }
        let simdi = self.acik_sohbet(w, kutu);
        let ayni = simdi.is_some() && simdi == *self.sohbet.borrow();
        self.supheli.set((!ayni).then(Instant::now));
        ayni
    }

    /// Ayni pencerede banka sayfasina gecilmis olabilir. Adres okumak yavas: yalniz baslik ya da alan degisince.
    fn adres_uygun(&self, w: &WindowInfo, kutu: &Element) -> bool {
        let simdi = (w.title.clone(), kutu.runtime_id.clone());
        if *self.denetlenen.borrow() == simdi {
            return true;
        }
        let uygun = match adres_oku(&*self.ogeler, w) {
            Some(a) => {
                self.web.set(true);
                !guvenlik::is_banking_host(host(&a))
            }
            None => !self.web.get(),
        };
        if uygun {
            *self.denetlenen.borrow_mut() = simdi;
        }
        uygun
    }

    /// Izin karti kapaninca odak alana doner.
    fn odagi_bekle(&self) {
        let bas = Instant::now();
        while self.yer() != Yer::Burada && bas.elapsed() < Duration::from_secs(1) {
            std::thread::sleep(Duration::from_millis(30));
        }
    }

    /// Metin ya da satir gonderir; acik secimin ustune asla.
    fn gir(&self, a: Action) -> Yazim {
        if !self.secimi_kapat() {
            return Yazim::Sonra;
        }
        let once = self.deger();
        self.sonuc(self.gonder(vec![a]), once)
    }

    fn gonder(&self, adimlar: Vec<Action>) -> Result<(), Hata> {
        let once = |e| Hata { once: true, e };
        let _yaziyor = Yazarken::ac();
        let o = self.e.observe(&ObserveOptions { image: false, ..Default::default() }).map_err(once)?;
        if o.window.as_ref().map(|w| w.hwnd) != Some(self.sabit.borrow().0.hwnd) || self.yer() != Yer::Burada {
            return Err(once(Error::Stale("yazi alani degisti".into())));
        }
        self.sohbeti_denetle(&o).map_err(once)?;
        let s = iptalli(self.stop, |c| self.e.act_with(Some(o.id), adimlar, &ActOptions { image: false, cancel: c.clone() }));
        let hata = s.steps.into_iter().find_map(|a| match a.status {
            StepStatus::Failed(e) => Some(e),
            _ => None,
        });
        hata.map_or(Ok(()), |e| Err(Hata { once: false, e }))
    }

    fn bas(&self, tus: &str) -> bool {
        self.gonder(vec![Action::Key { combo: tus.into() }]).is_ok()
    }

    fn geriye_sec(&self, mut kalan: usize) -> bool {
        while kalan > 0 {
            let n = kalan.min(motor::MAX_ACTIONS);
            match self.gonder(vec![Action::Key { combo: "shift+left".into() }; n]) {
                Ok(()) => self.secim.set(true),
                Err(h) => {
                    // Bir kismi secilmis olabilir.
                    self.secim.set(self.secim.get() || !h.once);
                    return false;
                }
            }
            kalan -= n;
        }
        true
    }

    /// Sabitlenen alandaki yazinin tamami; odak baska yerdeyse, okunamiyor ya da kirpilmissa None.
    fn deger(&self) -> Option<String> {
        let o = self.ogeler.focused().ok()??;
        (o.runtime_id == self.sabit.borrow().1.runtime_id).then_some(o.value)?.filter(|v| !v.ends_with('…'))
    }

    fn sonuc(&self, r: Result<(), Hata>, once: Option<String>) -> Yazim {
        let Err(h) = r else { return Yazim::Tamam };
        match h.e {
            Error::Blocked(_) | Error::Denied if self.stop.state() != GuardState::Stopped => Yazim::Olmaz("Bu alana yazma izni çıkmadı.".into()),
            _ if h.once => Yazim::Sonra,
            Error::Stale(m) => match yazilan_sayisi(&m) {
                Some(0) => Yazim::Sonra,
                Some(n) => Yazim::Kismen(n),
                // Motorun obur `Stale`leri tustan once olusur; yine de deger degistiyse yeniden yazilmaz.
                None if once.is_some() && self.deger().is_some_and(|d| once != Some(d)) => Yazim::Belirsiz,
                None => Yazim::Sonra,
            },
            _ if once.is_some() && once == self.deger() => Yazim::Sonra,
            _ => Yazim::Belirsiz,
        }
    }
}

impl Hedef for Pencere<'_> {
    fn yer(&self) -> Yer {
        // Basili Shift ya da Ctrl yazilani kisayola cevirir; birakilmasi beklenir.
        if (self.tus_basili)() {
            return Yer::Mesgul;
        }
        let Ok(Some(w)) = self.masaustu.foreground() else { return Yer::Mesgul };
        let s = self.sabit.borrow().clone();
        if w.hwnd != s.0.hwnd || guvenlik::is_blocked_window(&w) || guvenlik::is_banking_or_checkout(&w) {
            return Yer::Baska;
        }
        let o = match self.ogeler.focused() {
            Ok(Some(o)) if ayni_alan(&s.0, &s.1, &w, &o) => o,
            Ok(Some(_)) => return Yer::Baska,
            _ => return Yer::Mesgul,
        };
        let ayni_kutu = o.runtime_id == s.1.runtime_id;
        let ayni = if kisi_sohbeti(&s.0) {
            ayni_kutu && self.supheli.get().is_none() || self.sohbet_ayni(&w, &o)
        } else {
            ayni_kutu || yeniden_cizilmis(&s.0, &s.1, &w, &o)
        };
        if !ayni || !self.adres_uygun(&w, &o) {
            return Yer::Baska;
        }
        // Kutunun yeri de tazelenir: pencere tasinmis olabilir, sohbetin basligi kutuya gore aranir.
        self.sabit.borrow_mut().1 = o;
        Yer::Burada
    }
    fn ad(&self) -> String {
        pencere_adi(&self.sabit.borrow().0)
    }
    fn yaz(&self, metin: &str) -> Yazim {
        self.gir(Action::Type { text: metin.into() })
    }
    fn cok_satirli(&self) -> bool {
        let s = self.sabit.borrow();
        satir_tusu(&s.0, &s.1).is_some()
    }
    fn satir(&self) -> Yazim {
        let Some(tus) = ({ let s = self.sabit.borrow(); satir_tusu(&s.0, &s.1) }) else { return Yazim::Tamam };
        self.gir(Action::Key { combo: tus.into() })
    }
    fn sil(&self, metin: &str) -> Silme {
        let n = metin.chars().count();
        if n > SILME_SINIRI {
            return Silme::Olmadi("Son cümle çok uzun; onu elle sil.");
        }
        let birak = |m| {
            // Olmazsa `secim` acik kalir; alana donunce once o kapatilir.
            self.secimi_kapat();
            Silme::Olmadi(m)
        };
        if !self.secimi_kapat() || !self.geriye_sec(n) {
            return birak(YARIDA);
        }
        match (self.pano)(&|| self.bas("ctrl+c")) {
            Ok(m) if ayni_yazi(&m, metin) => {
                if !self.bas("delete") {
                    return birak(YARIDA);
                }
                self.secim.set(false);
                Silme::Tamam
            }
            Ok(_) => birak(SILINMEDI),
            Err(m) => birak(m),
        }
    }
    fn secim_acik(&self) -> bool {
        self.secim.get()
    }
    /// Secimi sag ucundan kapatir, imlec yazinin sonuna doner. Tus gitmediyse secim acik sayilir.
    fn secimi_kapat(&self) -> bool {
        if self.secim.get() && self.bas("right") {
            self.secim.set(false);
        }
        !self.secim.get()
    }
    fn bosluk_gerek(&self) -> bool {
        let v = self.ogeler.focused().ok().flatten().and_then(|o| o.value).unwrap_or_default();
        v.chars().last().is_some_and(|c| !c.is_whitespace())
    }
    fn yeniden_sabitle(&self) -> Result<(), String> {
        let (w, o, web) = onde(&*self.ogeler, &*self.masaustu)?;
        // Izin karti one gelmeden okunur.
        let sohbet = self.acik_sohbet(&w, &o);
        let k = kimlik(&w);
        let izinli = self.izinliler.borrow().contains(&k);
        if !izinli {
            if !(self.izin)(&pencere_adi(&w)) {
                return Err("İzin vermedin; oraya yazmıyorum.".into());
            }
            self.izinliler.borrow_mut().push(k);
        }
        // Ayni pencerede secim hala acik olabilir; baska pencerede yazilani etkilemez.
        if k != kimlik(&self.sabit.borrow().0) {
            self.secim.set(false);
        }
        *self.denetlenen.borrow_mut() = (w.title.clone(), o.runtime_id.clone());
        *self.sohbet.borrow_mut() = sohbet;
        *self.sabit.borrow_mut() = (w, o);
        self.web.set(web);
        self.supheli.set(None);
        self.odagi_bekle();
        Ok(())
    }
}

/// Web alanlari boslugu bolunmez bosluga, satiri CRLF'ye cevirebilir.
fn ayni_yazi(a: &str, b: &str) -> bool {
    let duz = |s: &str| s.replace("\r\n", "\n").replace(['\r', '\u{b}'], "\n").replace('\u{a0}', " ");
    duz(a) == duz(b)
}

/// Dikteyi onde duran alana baslatir ve bitene dek surer. `izin`: pencerenin adini alir; basta ve "buraya yaz"
/// ile yeni bir pencereye gecerken sorulur.
pub fn calistir(
    e: &Engine,
    stop: &StopToken,
    kulak: &Kulak,
    (ogeler, masaustu): (Arc<dyn Elements>, Arc<dyn Desktop>),
    izin: &dyn Fn(&str) -> bool,
    say: &dyn Fn(&str),
) -> Result<String, String> {
    let p = Pencere::yeni(e, stop, ogeler, masaustu, izin)?;
    if !izin(&p.ad()) {
        return Err("İzin vermedin; dikteyi başlatmadım.".into());
    }
    p.odagi_bekle();
    Ok(yurut(kulak, &p, say))
}

#[cfg(test)]
#[path = "dikte/tests.rs"]
mod tests;
