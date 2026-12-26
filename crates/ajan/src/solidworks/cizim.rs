//! Dogrulanmis parcayi SolidWorks'te cizer. Uzunluklar burada metreye cevrilir.
//!
//! COM ayri bir is parcaciginda (MTA) kosar: SolidWorks bir pencerede takilirsa cagiran beklemez,
//! geride kalan parcacik cagri dondugunde kendi belgesini kapatip ayari geri yukler.

use super::adim::{Adim, Arac, BelgeTuru, Duzlem};
use super::com::Arg::{self, Bos, Cikis, CikisM, CikisT, CikisY, Yok, M, S, T, Y};
use super::com::{Com, Nesne};
use super::parca::{beklenen, Delik, Govde, Hangi, KenarTip, Kenar, Parca, Yer};
use super::{farklar, Kimlik, Sonuc, Surucu, HANGI_DUZLEM, IPTAL};
use std::f64::consts::PI;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const PROGID: &str = "SldWorks.Application";
const ACILIS_SURE: Duration = Duration::from_secs(120);
/// Bu kadar suredir haber gelmiyorsa SolidWorks bir pencerede takilmistir.
const SESSIZLIK: Duration = Duration::from_secs(125);
const IPTAL_BEKLE: Duration = Duration::from_secs(15);
/// Acik SolidWorks'te tek adim (duzlem sec, eskiz ac) bundan uzun surmez.
const ADIM_SURE: Duration = Duration::from_secs(8);
const ARAC_SURE: Duration = Duration::from_secs(4);

const INPUT_DIM_VAL: i32 = 10; // swInputDimValOnCreate
const SABLON_KLASORLERI: i32 = 6; // swFileLocationsDocumentTemplates
const TAM_TANIMLI: f64 = 3.0; // swFullyConstrained
/// mm
const YAKIN: f64 = 1e-3;

enum Haber {
    Durum(String),
    Bitti,
}

/// Ayni anda tek cizim: ikincisi secimi ve etkin belgeyi karistirir. Geride kalan parcacik da kilidi tutar.
static SURUYOR: AtomicBool = AtomicBool::new(false);

struct Kilit;

impl Kilit {
    fn al() -> Result<Self, String> {
        if SURUYOR.swap(true, Ordering::AcqRel) {
            return Err("Zaten bir çizim sürüyor; bitmesini bekle.".into());
        }
        Ok(Self)
    }
}

impl Drop for Kilit {
    fn drop(&mut self) {
        SURUYOR.store(false, Ordering::Release);
    }
}

pub(super) struct SolidWorks;

impl Surucu for SolidWorks {
    fn cizdir(&self, p: &Parca, eski: Option<&Kimlik>, iptal: &dyn Fn() -> bool, durum: &dyn Fn(&str)) -> Result<Sonuc, String> {
        let (p, eski) = (p.clone(), eski.cloned());
        yurut(SESSIZLIK, iptal, durum, move |dur, gonder| calis(&p, eski.as_ref(), dur, gonder))
    }

    fn kapat(&self, k: &Kimlik, iptal: &dyn Fn() -> bool) -> Result<bool, String> {
        let k = k.clone();
        yurut(SESSIZLIK, iptal, &|_| {}, move |_, _| Ok(Nesne::etkin(PROGID)?.is_some_and(|app| dokunulmamisi_kapat(&app, &k))))
    }

    fn kaydet(&self, k: &Kimlik, yol: &Path, iptal: &dyn Fn() -> bool) -> Result<Kimlik, String> {
        let (k, yol) = (k.clone(), yol.to_path_buf());
        yurut(SESSIZLIK, iptal, &|_| {}, move |_, _| disa_yaz(&k, &yol))
    }

    fn adim(&self, a: Adim, iptal: &dyn Fn() -> bool, durum: &dyn Fn(&str)) -> Result<String, String> {
        // Yeni belge SolidWorks'u de baslatabilir.
        let sure = if matches!(a, Adim::Yeni(_)) { SESSIZLIK } else { ADIM_SURE };
        yurut(sure, iptal, durum, move |dur, gonder| adim_at(a, dur, gonder))
    }
}

/// `is`i COM'lu ayri is parcaciginda kosar; `sessizlik` boyunca haber gelmezse beklemeyi birakir.
fn yurut<T: Send + 'static>(
    sessizlik: Duration,
    iptal: &dyn Fn() -> bool,
    durum: &dyn Fn(&str),
    is: impl FnOnce(&AtomicBool, &Sender<Haber>) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let kilit = Kilit::al()?;
    let (gonder, al) = channel();
    let dur = Arc::new(AtomicBool::new(false));
    let d = dur.clone();
    let sonuc = Arc::new(Mutex::new(None));
    let yaz = sonuc.clone();
    std::thread::Builder::new()
        .name("solidworks".into())
        .spawn(move || {
            super::com::birakma_bagla(d.clone());
            let r = Com::ac().and_then(|_com| is(&d, &gonder));
            drop(kilit);
            *yaz.lock().unwrap_or_else(|x| x.into_inner()) = Some(r);
            let _ = gonder.send(Haber::Bitti);
        })
        .map_err(|e| format!("Çizim başlatılamadı: {e}"))?;
    let mut son = Instant::now();
    let mut iptal_ani = None;
    loop {
        match al.recv_timeout(Duration::from_millis(100)) {
            Ok(Haber::Durum(m)) => {
                son = Instant::now();
                durum(&m);
            }
            Ok(Haber::Bitti) | Err(RecvTimeoutError::Disconnected) => {
                let r = sonuc.lock().unwrap_or_else(|x| x.into_inner()).take();
                return r.unwrap_or_else(|| Err("Çizim beklenmedik biçimde durdu.".into()));
            }
            Err(RecvTimeoutError::Timeout) => {}
        }
        if iptal_ani.is_none() && iptal() {
            dur.store(true, Ordering::Relaxed);
            iptal_ani = Some(Instant::now());
        }
        if iptal_ani.is_some_and(|a| a.elapsed() > IPTAL_BEKLE) {
            return Err(format!("{IPTAL} SolidWorks yanıt vermediği için yarım parça açık kalmış olabilir."));
        }
        if son.elapsed() > sessizlik {
            dur.store(true, Ordering::Relaxed);
            return Err("SolidWorks yanıt vermiyor. Lisans, giriş ya da başka bir iletişim penceresi açık olabilir; \
                        ona bakıp yeniden dene."
                .into());
        }
    }
}

fn dur_mu(dur: &AtomicBool) -> Result<(), String> {
    if dur.load(Ordering::Relaxed) {
        return Err(IPTAL.into());
    }
    Ok(())
}

fn calis(p: &Parca, eski: Option<&Kimlik>, dur: &AtomicBool, gonder: &Sender<Haber>) -> Result<Sonuc, String> {
    let app = baglan(dur, gonder)?;
    let _ayar = OlcuSorma::kapat(&app)?;
    let belge = Belge::yeni(&app)?;
    let c = Cizici { belge: &belge, dur, gonder, m: Moduller::al(&belge.doc)?, gevsek: Default::default() };
    let hizli = Hizli::ac(&app, &belge.doc);
    let cizilen = c.ciz(p);
    drop(hizli);
    match cizilen {
        Ok(mut s) => {
            s.kimlik = kimlik(&app, &belge.doc);
            // Tutmayan cizimde eski parca kullaniciya kalsin.
            if farklar(&beklenen(p), &s).is_empty() {
                // Zaten acik olmayan belge icin bir sey soylenmez.
                s.eski_kapandi = eski.filter(|k| !matches!(bul(&app, k), Ok(None))).map(|k| dokunulmamisi_kapat(&app, k));
                // Belge kapaninca SolidWorks one kullanicinin baska belgesini getirebilir.
                if s.eski_kapandi == Some(true) {
                    let _ = belge.one_al();
                }
            }
            Ok(s)
        }
        // Iptal ya da hata: yarim kalan yalniz bizim belgemiz, kapatilir.
        Err(e) => match belge.kapat() {
            Ok(()) if e == IPTAL => Err(e),
            Ok(()) => Err(format!("{e} Yarım kalan parça kapatıldı.")),
            Err(_) => Err(format!("{e} Yarım kalan \"{}\" kapatılamadı; kaydedilmedi.", belge.baslik)),
        },
    }
}

/// Kullanicinin etkin belgesinde tek adim. Yeni belge disinda SolidWorks baslatilmaz: calisacak belge olmazdi.
fn adim_at(a: Adim, dur: &AtomicBool, gonder: &Sender<Haber>) -> Result<String, String> {
    if !matches!(a, Adim::Yeni(_)) && Nesne::etkin(PROGID)?.is_none() {
        return Err("SolidWorks açık değil. “SolidWorks'te yeni parça aç” dersen açarım.".into());
    }
    let app = baglan(dur, gonder)?;
    if let Adim::Yeni(t) = a {
        let ad = ["parça", "montaj", "teknik resim"][t as usize];
        return Ok(format!("Yeni {ad} açıldı: \"{}\".", yeni_belge(&app, t)?.1));
    }
    let doc = app.nesne_varsa("ActiveDoc", vec![])?.ok_or("SolidWorks'te açık belge yok. Önce “yeni parça aç” de.")?;
    let resim = doc.sayi("GetType", vec![])? == 3.0;
    let eskiz = doc.nesne("SketchManager", vec![])?;
    let etkin = || eskiz.nesne_varsa("ActiveSketch", vec![]);
    let duzlem_sec = |d: Duzlem| {
        if resim {
            return Err("Teknik resimde ana düzlem yok; parça ya da montaj belgesine geç.".to_string());
        }
        sec(&duzlemler(&doc)?[d as usize], false, 0)
    };
    match a {
        Adim::Yeni(_) => {}
        Adim::Duzlem(d) => duzlem_sec(d)?,
        Adim::Eskiz(d) => {
            // InsertSketch acik eskizi kapatir.
            if etkin()?.is_some() {
                return Err("Zaten açık bir eskiz var; önce “sketch'i bitir” de.".into());
            }
            match d {
                Some(d) => duzlem_sec(d)?,
                None if resim => return Err("Teknik resimde eskiz açmaya gerek yok; doğrudan çizim aracını seç.".into()),
                None if doc.nesne("SelectionManager", vec![])?.sayi("GetSelectedObjectCount2", vec![T(-1)])? == 0.0 => {
                    return Err(HANGI_DUZLEM.into());
                }
                None => {}
            }
            eskiz.cagir("InsertSketch", vec![M(true)])?;
            if etkin()?.is_none() {
                return Err("SolidWorks burada eskiz açamadı; bir düzlem ya da düz yüzey seçili olmalı.".into());
            }
        }
        Adim::Arac(a) => {
            if !resim && etkin()?.is_none() {
                return Err("Önce eskiz açılmalı. Ör. “ön düzlemde sketch aç”.".into());
            }
            dur_mu(dur)?;
            arac_sec(&app, arac_komutu(a), dur)?;
        }
        Adim::Bitir => {
            let Some(e) = etkin()? else { return Err("Açık eskiz yok.".into()) };
            let komut = if e.mantik("Is3D", vec![])? { "Insert3DSketch" } else { "InsertSketch" };
            eskiz.cagir(komut, vec![M(true)])?;
            if etkin()?.is_some() {
                return Err("SolidWorks eskizi kapatmadı; açık bir komut varsa bitirip yeniden dene.".into());
            }
        }
    }
    Ok(match a {
        Adim::Eskiz(Some(d)) => format!("{} düzlemde eskiz açıldı.", d.ad()),
        Adim::Duzlem(d) => format!("{} düzlem seçildi.", d.ad()),
        Adim::Arac(a) => format!("{} aracı seçildi.", ["Çizgi", "Daire", "Dikdörtgen", "3 noktalı yay"][a as usize]),
        Adim::Bitir => "Eskiz bitirildi.".into(),
        _ => "Eskiz açıldı.".into(),
    })
}

/// Ekranda etkin olan komutun numarasi.
fn etkin_komut(app: &Nesne) -> Result<Option<i32>, String> {
    let (mut no, mut baslik, mut etkin) = (0, Default::default(), 0);
    app.cagir("GetRunningCommandInfo", vec![CikisT(&mut no), CikisY(&mut baslik), CikisM(&mut etkin)])?;
    Ok((etkin != 0).then_some(no))
}

/// RunCommand bir denemede hic donmedi: ayri is parcaciginda calisir, sonuc etkin komuttan okunur.
fn arac_sec(app: &Nesne, no: i32, dur: &AtomicBool) -> Is {
    // Etkin arac yeniden calistirilirsa kapanir.
    if etkin_komut(app)? == Some(no) {
        return Ok(());
    }
    // Beklemekten vazgecilince mesgul SolidWorks'e yeniden denenen komut sonradan arac degistirmesin.
    let birak = Arc::new(AtomicBool::new(false));
    let b = birak.clone();
    std::thread::Builder::new()
        .name("solidworks-arac".into())
        .spawn(move || {
            super::com::birakma_bagla(b);
            let _ = Com::ac().and_then(|_com| match Nesne::etkin(PROGID)? {
                Some(app) => app.mantik("RunCommand", vec![T(no), Y("")]),
                None => Ok(false),
            });
        })
        .map_err(|e| format!("Araç seçilemedi: {e}"))?;
    let bas = Instant::now();
    while bas.elapsed() < ARAC_SURE && !dur.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(100));
        if etkin_komut(app)? == Some(no) {
            return Ok(());
        }
    }
    birak.store(true, Ordering::Relaxed);
    dur_mu(dur)?;
    Err("SolidWorks aracı seçemedi; açık bir komut varsa bitirip yeniden dene.".into())
}

/// swCommands_e: Line, Circle, Rectangle, 3PointArc.
fn arac_komutu(a: Arac) -> i32 {
    [43, 46, 79, 80][a as usize]
}

/// Belgenin icerik izi: kullanici bir sey degistirdiyse tutmaz. Okunamayan alan hatadir; iz yoksa belge kapatilmaz.
fn imza(doc: &Nesne) -> Result<String, String> {
    let uzanti = doc.nesne("Extension", vec![])?;
    let mut o = format!(
        "{}|{}|{}|{}|{:?}|{}",
        doc.sayi("GetUpdateStamp", vec![])?,
        uzanti.sayi("NeedsRebuild2", vec![])?,
        uzanti.nesne("CustomPropertyManager", vec![Y("")])?.sayi("Count", vec![])?,
        doc.metin("MaterialIdName", vec![])?,
        doc.sayilar("MaterialPropertyValues", vec![])?,
        doc.nesne("SketchManager", vec![])?.nesne_varsa("ActiveSketch", vec![])?.is_some(),
    );
    let mut f = doc.nesne_varsa("FirstFeature", vec![])?;
    while let Some(n) = f {
        o.push_str(&format!("|{}:{}", n.metin("GetTypeName2", vec![])?, n.metin("Name", vec![])?));
        f = n.nesne_varsa("GetNextFeature", vec![])?;
    }
    Ok(o)
}

/// Okunamayan alan bos kalir; boyle bir kimlik hicbir belgeye uymaz.
fn kimlik(app: &Nesne, doc: &Nesne) -> Kimlik {
    Kimlik {
        surec: app.sayi("GetProcessID", vec![]).map_or(0, |s| s as i64),
        baslik: doc.metin("GetTitle", vec![]).unwrap_or_default(),
        yol: doc.metin("GetPathName", vec![]).unwrap_or_default(),
        imza: imza(doc).ok(),
    }
}

fn bul(app: &Nesne, k: &Kimlik) -> Result<Option<Nesne>, String> {
    if k.surec == 0 || k.baslik.is_empty() || app.sayi("GetProcessID", vec![])? as i64 != k.surec {
        return Ok(None);
    }
    for d in app.nesneler("GetDocuments", vec![])? {
        if d.metin("GetTitle", vec![])? == k.baslik && d.metin("GetPathName", vec![])? == k.yol {
            return Ok(Some(d));
        }
    }
    Ok(None)
}

/// SolidWorks belgeyi yalniz basligiyla kapatir ve one alir: ayni baslikli ikinci belge (or. uzantisi
/// gizlenen kayitli dosya) varken bizimki secilemez.
fn tek_baslik(app: &Nesne, baslik: &str) -> Result<bool, String> {
    let sade = |b: &str| {
        let b = b.to_lowercase();
        b.strip_suffix(".sldprt").map(str::to_string).unwrap_or(b)
    };
    let mut n = 0;
    for d in app.nesneler("GetDocuments", vec![])? {
        n += usize::from(sade(&d.metin("GetTitle", vec![])?) == sade(baslik));
    }
    Ok(n == 1)
}

/// Bizim cizdigimiz, kaydedilmemis ve o gunden beri degismemis belgeyi kapatir; en kucuk kuskuda dokunmaz.
fn dokunulmamisi_kapat(app: &Nesne, k: &Kimlik) -> bool {
    let dene = || -> Result<bool, String> {
        let (Some(iz), true) = (&k.imza, k.yol.is_empty()) else { return Ok(false) };
        let Some(doc) = bul(app, k)? else { return Ok(false) };
        // Montaj ya da teknik resim kaydedilmemis parcayi kullaniyor olabilir (1: parca).
        for d in app.nesneler("GetDocuments", vec![])? {
            if d.sayi("GetType", vec![])? != 1.0 {
                return Ok(false);
            }
        }
        if imza(&doc)? != *iz || !tek_baslik(app, &k.baslik)? {
            return Ok(false);
        }
        app.cagir("CloseDoc", vec![Y(&k.baslik)])?;
        Ok(bul(app, k)?.is_none())
    };
    dene().unwrap_or(false)
}

/// Bicimi uzanti belirler. `yol` cagiranca var olmayan bir addir.
fn disa_yaz(k: &Kimlik, yol: &Path) -> Result<Kimlik, String> {
    const YOK: &str = super::ACIK_DEGIL;
    let app = Nesne::etkin(PROGID)?.ok_or(YOK)?;
    let belge = Belge { doc: bul(&app, k)?.ok_or(YOK)?, app: &app, baslik: k.baslik.clone() };
    belge.one_al()?;
    // Secim varsa yalniz o disa aktarilir.
    belge.doc.cagir("ClearSelection2", vec![M(true)])?;
    let (mut hata, mut uyari) = (0, 0);
    // 1: sessiz.
    let ad = yol.to_string_lossy();
    let v = vec![Y(&ad), T(0), T(1), Yok, CikisT(&mut hata), CikisT(&mut uyari)];
    let oldu = belge.doc.nesne("Extension", vec![])?.mantik("SaveAs", v)?;
    if !oldu || !yol.metadata().is_ok_and(|m| m.len() > 0) {
        return Err(format!("SolidWorks dosyayı kaydedemedi (hata {hata})."));
    }
    let (baslik, yol) = (belge.doc.metin("GetTitle", vec![])?, belge.doc.metin("GetPathName", vec![])?);
    Ok(Kimlik { baslik, yol, ..k.clone() })
}

/// Acik SolidWorks'e baglanir, yoksa baslatip hazir olmasini bekler.
fn baglan(dur: &AtomicBool, gonder: &Sender<Haber>) -> Result<Nesne, String> {
    let bas = Instant::now();
    let app = match Nesne::etkin(PROGID)? {
        Some(a) => a,
        None => {
            let _ = gonder.send(Haber::Durum("SolidWorks başlatılıyor…".into()));
            let a = Nesne::baslat(PROGID)?;
            a.ata("Visible", M(true))?;
            // Biz baglantiyi birakinca kapanmasin; belge kullaniciya kalacak.
            a.ata("UserControl", M(true))?;
            a
        }
    };
    while !app.mantik("StartupProcessCompleted", vec![])? {
        dur_mu(dur)?;
        if bas.elapsed() > ACILIS_SURE {
            return Err("SolidWorks 120 saniyede hazır olmadı. Lisans ya da giriş penceresi açık olabilir; \
                        ona bakıp yeniden dene."
                .into());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    dur_mu(dur)?;
    Ok(app)
}

/// Olcu eklerken deger penceresi acilmasin; eski ayar Drop'ta (hata ve panikte de) geri yuklenir.
/// Cizim surerken ekran ve agac her adimda yenilenmez. Yalniz hiz icindir: hatalar yok sayilir,
/// her cikista eski haline doner.
struct Hizli<'a> {
    app: &'a Nesne,
    doc: &'a Nesne,
    gorunum: Option<Nesne>,
    agac: Option<Nesne>,
}

impl<'a> Hizli<'a> {
    fn ac(app: &'a Nesne, doc: &'a Nesne) -> Self {
        let h = Self {
            app,
            doc,
            gorunum: doc.nesne_varsa("ActiveView", vec![]).ok().flatten(),
            agac: doc.nesne_varsa("FeatureManager", vec![]).ok().flatten(),
        };
        h.yaz(false);
        h
    }

    fn yaz(&self, acik: bool) {
        let _ = self.app.ata("CommandInProgress", M(!acik));
        if let Some(a) = &self.agac {
            let _ = a.ata("EnableFeatureTree", M(acik));
        }
        if let Some(g) = &self.gorunum {
            let _ = g.ata("EnableGraphicsUpdate", M(acik));
        }
    }
}

impl Drop for Hizli<'_> {
    fn drop(&mut self) {
        self.yaz(true);
        let _ = self.doc.cagir("ViewZoomtofit2", vec![]);
        let _ = self.doc.cagir("GraphicsRedraw2", vec![]);
    }
}

struct OlcuSorma<'a>(&'a Nesne, bool);

impl<'a> OlcuSorma<'a> {
    fn kapat(app: &'a Nesne) -> Result<Self, String> {
        let eski = app.mantik("GetUserPreferenceToggle", vec![T(INPUT_DIM_VAL)])?;
        let b = Self(app, eski);
        if eski {
            app.cagir("SetUserPreferenceToggle", vec![T(INPUT_DIM_VAL), M(false)])?;
        }
        Ok(b)
    }
}

impl Drop for OlcuSorma<'_> {
    fn drop(&mut self) {
        if self.1 {
            let _ = self.0.cagir("SetUserPreferenceToggle", vec![T(INPUT_DIM_VAL), M(true)]);
        }
    }
}

struct Belge<'a> {
    app: &'a Nesne,
    doc: Nesne,
    baslik: String,
}

impl<'a> Belge<'a> {
    fn yeni(app: &'a Nesne) -> Result<Self, String> {
        let (doc, baslik) = yeni_belge(app, BelgeTuru::Parca)?;
        Ok(Self { app, doc, baslik })
    }

    /// Yalniz bizim actigimiz, hala kaydedilmemis ve adi degismemis belgeyi kapatir.
    fn kapat(&self) -> Result<(), String> {
        if self.doc.metin("GetTitle", vec![])? != self.baslik || !self.doc.metin("GetPathName", vec![])?.is_empty() {
            return Err("belge değişmiş".into());
        }
        if !tek_baslik(self.app, &self.baslik)? {
            return Err("aynı adlı başka belge açık".into());
        }
        self.app.cagir("CloseDoc", vec![Y(&self.baslik)]).map(drop)
    }

    /// Kullanici baska belgeye gecmisse eskiz komutlari oraya gitmesin.
    fn one_al(&self) -> Result<(), String> {
        // Uzantilar gizliyken kayitli "Parça1.SLDPRT" de ayni basligi tasir: yol da karsilastirilir.
        let yol = self.doc.metin("GetPathName", vec![])?;
        let onde = || -> Result<bool, String> {
            let Some(e) = self.app.nesne_varsa("ActiveDoc", vec![])? else { return Ok(false) };
            Ok(e.metin("GetTitle", vec![])? == self.baslik && e.metin("GetPathName", vec![])? == yol)
        };
        if onde()? {
            return Ok(());
        }
        if !tek_baslik(self.app, &self.baslik)? {
            return Err("Aynı adlı başka bir SolidWorks belgesi açık.".into());
        }
        let mut h = 0;
        self.app.cagir("ActivateDoc3", vec![Y(&self.baslik), M(false), T(1), CikisT(&mut h)])?;
        if onde()? { Ok(()) } else { Err("SolidWorks çizilen parçayı öne alamadı.".into()) }
    }
}

fn yeni_belge(app: &Nesne, tur: BelgeTuru) -> Result<(Nesne, String), String> {
    let sablon = sablon_bul(app, tur)?;
    let doc = app
        .nesne_varsa("NewDocument", vec![Y(&sablon.to_string_lossy()), T(0), S(0.0), S(0.0)])?
        .ok_or("SolidWorks yeni belge açamadı.")?;
    let baslik = doc.metin("GetTitle", vec![])?;
    // Kaydedilmis bir belge asla bizim degildir.
    if baslik.is_empty() || !doc.metin("GetPathName", vec![])?.is_empty() {
        return Err("SolidWorks yeni belge vermedi.".into());
    }
    Ok((doc, baslik))
}

fn sablonlar(k: &Path, derin: usize, uzanti: &str) -> Vec<PathBuf> {
    let (mut dosya, mut alt) = (vec![], vec![]);
    for g in std::fs::read_dir(k).into_iter().flatten().flatten() {
        let y = g.path();
        if y.is_dir() {
            alt.push(y);
        } else if y.extension().is_some_and(|u| u.eq_ignore_ascii_case(uzanti)) {
            dosya.push(y);
        }
    }
    dosya.sort();
    if derin > 0 {
        dosya.extend(alt.iter().flat_map(|a| sablonlar(a, derin - 1, uzanti)));
    }
    dosya
}

fn sablon_bul(app: &Nesne, tur: BelgeTuru) -> Result<PathBuf, String> {
    // swDefaultTemplatePart, swDefaultTemplateAssembly, swDefaultTemplateDrawing
    let (ayar, uzanti, ad) = [(8, "prtdot", "parça"), (9, "asmdot", "montaj"), (10, "drwdot", "teknik resim")][tur as usize];
    let varsayilan = PathBuf::from(app.metin("GetUserPreferenceStringValue", vec![T(ayar)])?);
    if varsayilan.is_file() {
        return Ok(varsayilan);
    }
    let klasorler = app.metin("GetUserPreferenceStringValue", vec![T(SABLON_KLASORLERI)])?;
    let kok = PathBuf::from(std::env::var_os("ProgramData").unwrap_or_default()).join("SOLIDWORKS");
    klasorler
        .split(';')
        .filter(|k| !k.trim().is_empty())
        .map(|k| sablonlar(Path::new(k.trim()), 1, uzanti))
        .chain(std::iter::once_with(|| sablonlar(&kok, 2, uzanti)))
        .find_map(|s| s.into_iter().next())
        .ok_or_else(|| format!("SolidWorks {ad} şablonu bulunamadı; Seçenekler > Varsayılan Şablonlar'dan bir tane seç."))
}

struct Moduller {
    uzanti: Nesne,
    eskiz: Nesne,
    ozellik: Nesne,
}

impl Moduller {
    fn al(doc: &Nesne) -> Result<Self, String> {
        Ok(Self {
            uzanti: doc.nesne("Extension", vec![])?,
            eskiz: doc.nesne("SketchManager", vec![])?,
            ozellik: doc.nesne("FeatureManager", vec![])?,
        })
    }
}

struct Cizici<'a> {
    belge: &'a Belge<'a>,
    dur: &'a AtomicBool,
    gonder: &'a Sender<Haber>,
    m: Moduller,
    gevsek: std::cell::RefCell<Vec<String>>,
}

type Is = Result<(), String>;

fn m(mm: f64) -> Arg<'static> {
    S(mm / 1000.0)
}

fn sec(n: &Nesne, ekle: bool, isaret: i32) -> Is {
    if n.mantik("Select2", vec![M(ekle), T(isaret)])? {
        return Ok(());
    }
    Err("SolidWorks'te öğe seçilemedi.".into())
}

/// Ozellik: cekme/kesme girdisi. None: boydan.
fn uc_kosul(derin: Option<f64>) -> (i32, f64) {
    derin.map_or((1, 0.0), |d| (0, d))
}

/// Agacta en ustteki uc duzlem: on, ust, sag. Ad dile bagli, tur degil.
fn duzlemler(doc: &Nesne) -> Result<Vec<Nesne>, String> {
    let mut o = vec![];
    let mut f = doc.nesne_varsa("FirstFeature", vec![])?;
    while let Some(n) = f {
        f = n.nesne_varsa("GetNextFeature", vec![])?;
        if n.metin("GetTypeName2", vec![])? == "RefPlane" {
            o.push(n);
            if o.len() == 3 {
                return Ok(o);
            }
        }
    }
    Err("Belgede ana düzlemler bulunamadı.".into())
}

impl Cizici<'_> {
    fn doc(&self) -> &Nesne {
        &self.belge.doc
    }

    /// Her adimin basi: iptal, ilerleme satiri, belge onde mi.
    fn adim(&self, ad: &str) -> Is {
        dur_mu(self.dur)?;
        let _ = self.gonder.send(Haber::Durum(format!("SolidWorks: {ad}…")));
        self.belge.one_al()
    }

    fn ciz(&self, p: &Parca) -> Result<Sonuc, String> {
        self.adim("gövde")?;
        self.govde(&p.govde)?;
        if let (Some(r), Govde::Plaka { en, boy, .. }) = (p.kose_radyus, &p.govde) {
            self.adim("köşe radyüsü")?;
            let k: Vec<Nesne> = self
                .kenarlar()?
                .into_iter()
                .filter(|(_, u)| matches!(u, Uc::Dogru(a, b) if (a[0] - b[0]).abs() < YAKIN && (a[1] - b[1]).abs() < YAKIN
                    && (a[0].abs() - en / 2.0).abs() < YAKIN && (a[1].abs() - boy / 2.0).abs() < YAKIN))
                .map(|(n, _)| n)
                .collect();
            self.kenar_isle(&k, 4, KenarTip::Yuvarlama, r)?;
        }
        for d in &p.delikler {
            self.adim("delikler")?;
            self.delik(p, d)?;
        }
        for c in &p.cepler {
            self.adim("cep")?;
            let yuz = self.ust_yuz(p.govde.yukseklik())?;
            let e = self.eskiz(Some(&yuz), || self.dikdortgen([c.x, c.y], c.en, c.boy))?;
            self.kes(&e, Some(c.derinlik))?;
        }
        if let Some(k) = p.kenar {
            self.adim("pah/yuvarlama")?;
            self.dis_kenarlar(p, k)?;
        }
        self.adim("doğrulama")?;
        self.doc().cagir("ClearSelection2", vec![M(true)])?;
        self.doc().cagir("ForceRebuild3", vec![M(false)])?;
        let s = self.olc()?;
        // Gorunus cizimin parcasi degil; tutmazsa sonuc bozulmasin.
        let _ = self.doc().cagir("ShowNamedView2", vec![Y("*Isometric"), T(7)]);
        let _ = self.doc().cagir("ViewZoomtofit2", vec![]);
        dur_mu(self.dur)?;
        Ok(s)
    }

    fn son_ozellik(&self) -> Result<Nesne, String> {
        self.doc().nesne("FeatureByPositionReverse", vec![T(0)])
    }

    /// `yuz` yoksa on duzleme cizer. Eskiz ozelligini dondurur.
    fn eskiz(&self, yuz: Option<&Nesne>, f: impl FnOnce() -> Is) -> Result<Nesne, String> {
        self.doc().cagir("ClearSelection2", vec![M(true)])?;
        match yuz {
            Some(y) => sec(y, false, 0)?,
            None => sec(&duzlemler(self.doc())?[0], false, 0)?,
        }
        self.m.eskiz.cagir("InsertSketch", vec![M(true)])?;
        let etkin = self.m.eskiz.nesne("ActiveSketch", vec![]).map_err(|_| "SolidWorks eskiz açamadı.".to_string())?;
        f()?;
        let durum = etkin.sayi("GetConstrainedStatus", vec![])?;
        self.doc().cagir("ClearSelection2", vec![M(true)])?;
        self.m.eskiz.cagir("InsertSketch", vec![M(true)])?;
        let e = self.son_ozellik()?;
        if durum != TAM_TANIMLI {
            let hal = if durum == 4.0 { "fazla tanımlı" } else { "eksik tanımlı" };
            self.gevsek.borrow_mut().push(format!("{} ({hal})", e.metin("Name", vec![])?));
        }
        Ok(e)
    }

    /// Veritabanina dogrudan cizer: yakalama ve otomatik iliski devreye girmez.
    fn ham_ciz<T>(&self, f: impl FnOnce(&Nesne) -> Result<T, String>) -> Result<T, String> {
        let e = &self.m.eskiz;
        e.ata("AddToDB", M(true))?;
        let r = f(e);
        e.ata("AddToDB", M(false))?;
        r
    }

    fn sec_hepsi(&self, n: &[&Nesne]) -> Is {
        self.doc().cagir("ClearSelection2", vec![M(true)])?;
        for (i, n) in n.iter().enumerate() {
            if !n.mantik("Select4", vec![M(i > 0), Yok])? {
                return Err("Eskiz öğesi seçilemedi.".into());
            }
        }
        Ok(())
    }

    fn iliski(&self, n: &[&Nesne], tur: &str) -> Is {
        self.sec_hepsi(n)?;
        self.doc().cagir("SketchAddConstraints", vec![Y(tur)]).map(drop)
    }

    /// Secilenlere eskiz baslangic noktasini ekleyip iliski kurar.
    fn sifira(&self, n: &[&Nesne], tur: &str) -> Is {
        self.sec_hepsi(n)?;
        self.sifir_sec()?;
        self.doc().cagir("SketchAddConstraints", vec![Y(tur)]).map(drop)
    }

    fn sifir_sec(&self) -> Is {
        let v = vec![Y(""), Y("EXTSKETCHPOINT"), S(0.0), S(0.0), S(0.0), M(true), T(0), Yok, T(0)];
        if self.m.uzanti.mantik("SelectByID2", v)? {
            return Ok(());
        }
        Err("Başlangıç noktası seçilemedi.".into())
    }

    /// Secili ogelere olcu koyar; olcu beklenen degeri gostermiyorsa hata.
    fn olcu_koy(&self, komut: &str, [x, y]: [f64; 2], beklenen: f64) -> Is {
        let g = self.doc().nesne(komut, vec![m(x), m(y), S(0.0)])?;
        self.olcu_dogrula(&g, beklenen)
    }

    fn olcu_dogrula(&self, g: &Nesne, beklenen: f64) -> Is {
        let d = g.nesne("GetDimension2", vec![T(0)])?.sayi("SystemValue", vec![])? * 1000.0;
        if (d.abs() - beklenen).abs() > YAKIN {
            return Err(format!("SolidWorks ölçüyü {beklenen} yerine {d} mm okudu."));
        }
        Ok(())
    }

    fn olcu(&self, n: &[&Nesne], yer: [f64; 2], beklenen: f64) -> Is {
        self.sec_hepsi(n)?;
        self.olcu_koy("AddDimension2", yer, beklenen)
    }

    /// Kapali cokgen; yatay/dusey iliskileriyle. Kenarlar sirayla.
    fn cokgen(&self, k: &[[f64; 2]]) -> Result<Vec<Nesne>, String> {
        let c = self.ham_ciz(|e| {
            (0..k.len())
                .map(|i| {
                    let (a, b) = (k[i], k[(i + 1) % k.len()]);
                    e.nesne("CreateLine", vec![m(a[0]), m(a[1]), S(0.0), m(b[0]), m(b[1]), S(0.0)])
                })
                .collect::<Result<Vec<_>, _>>()
        })?;
        for (i, n) in c.iter().enumerate() {
            let (a, b) = (k[i], k[(i + 1) % k.len()]);
            self.iliski(&[n], if a[1] == b[1] { "sgHORIZONTAL2D" } else { "sgVERTICAL2D" })?;
        }
        Ok(c)
    }

    /// Noktanin sifira gore yeri: sifir olan eksende hizalama, degilse olcu.
    fn yerlestir(&self, n: &Nesne, [x, y]: [f64; 2]) -> Is {
        if x == 0.0 && y == 0.0 {
            return self.sifira(&[n], "sgCOINCIDENT");
        }
        for (d, komut, hiza, yer) in [
            (x, "AddHorizontalDimension2", "sgVERTICALPOINTS2D", [x / 2.0, y - 5.0]),
            (y, "AddVerticalDimension2", "sgHORIZONTALPOINTS2D", [x - 5.0, y / 2.0]),
        ] {
            if d == 0.0 {
                self.sifira(&[n], hiza)?;
            } else {
                self.sec_hepsi(&[n])?;
                self.sifir_sec()?;
                self.olcu_koy(komut, yer, d.abs())?;
            }
        }
        Ok(())
    }

    /// Merkezi `o` olan dikdortgen: kosegenin ortasi merkeze bagli, iki olcu.
    fn dikdortgen(&self, o: [f64; 2], en: f64, boy: f64) -> Is {
        let (a, b) = (en / 2.0, boy / 2.0);
        let k = [[o[0] - a, o[1] - b], [o[0] + a, o[1] - b], [o[0] + a, o[1] + b], [o[0] - a, o[1] + b]];
        let c = self.cokgen(&k)?;
        let (kosegen, orta) = self.ham_ciz(|e| {
            let g = e.nesne("CreateCenterLine", vec![m(k[0][0]), m(k[0][1]), S(0.0), m(k[2][0]), m(k[2][1]), S(0.0)])?;
            Ok((g, e.nesne("CreatePoint", vec![m(o[0]), m(o[1]), S(0.0)])?))
        })?;
        self.iliski(&[&orta, &kosegen], "sgATMIDDLE")?;
        self.yerlestir(&orta, o)?;
        self.olcu(&[&c[0]], [o[0], o[1] - b - 8.0], en)?;
        self.olcu(&[&c[1]], [o[0] + a + 8.0, o[1]], boy)
    }

    fn daire(&self, [x, y]: [f64; 2], cap: f64) -> Result<Nesne, String> {
        self.ham_ciz(|e| e.nesne("CreateCircleByRadius", vec![m(x), m(y), S(0.0), m(cap / 2.0)]))
    }

    fn cap_olcusu(&self, d: &Nesne, [x, y]: [f64; 2], cap: f64) -> Is {
        self.olcu(&[d], [x + cap * 0.6, y + cap * 0.6], cap)
    }

    fn govde(&self, g: &Govde) -> Is {
        let e = match g {
            Govde::Plaka { en, boy, .. } => self.eskiz(None, || self.dikdortgen([0.0, 0.0], *en, *boy))?,
            Govde::Silindir { cap, .. } => self.eskiz(None, || self.halka(&[*cap]))?,
            Govde::Boru { dis_cap, ic_cap, et, .. } => {
                self.eskiz(None, || self.halka(&[*dis_cap, Govde::boru_ic(*dis_cap, *ic_cap, *et)]))?
            }
            Govde::LProfil { yatay: a, dikey: b, et, .. } => self.eskiz(None, || {
                let c = self.cokgen(&[[0.0, 0.0], [*a, 0.0], [*a, *et], [*et, *et], [*et, *b], [0.0, *b]])?;
                self.sifira(&[&c[0].nesne("GetStartPoint2", vec![])?], "sgCOINCIDENT")?;
                self.iliski(&[&c[1], &c[4]], "sgSAMELENGTH")?;
                self.olcu(&[&c[0]], [a / 2.0, -8.0], *a)?;
                self.olcu(&[&c[5]], [-8.0, b / 2.0], *b)?;
                self.olcu(&[&c[1]], [a + 8.0, et / 2.0], *et)
            })?,
            Govde::Mil { .. } => return self.mil(g),
        };
        sec(&e, false, 0)?;
        let bos = || vec![M(false), M(false), M(false), M(false), S(0.0), S(0.0), M(false), M(false), M(false), M(false)];
        let mut v = vec![M(true), M(false), M(false), T(0), T(0), m(g.yukseklik()), S(0.0)];
        v.extend(bos());
        v.extend([M(true), M(false), M(true), T(0), S(0.0), M(false)]);
        self.m.ozellik.nesne("FeatureExtrusion3", v).map(drop).map_err(|e| format!("Gövde çekilemedi. {e}"))
    }

    fn halka(&self, caplar: &[f64]) -> Is {
        for c in caplar {
            let d = self.daire([0.0, 0.0], *c)?;
            self.sifira(&[&d.nesne("GetCenterPoint2", vec![])?], "sgCOINCIDENT")?;
            self.cap_olcusu(&d, [0.0, 0.0], *c)?;
        }
        Ok(())
    }

    /// Yarim kesit X ekseni cevresinde dondurulur; olculer cap olarak konur.
    fn mil(&self, g: &Govde) -> Is {
        let Govde::Mil { kademeler } = g else { return Ok(()) };
        let toplam = g.yukseklik();
        let mut k = vec![[0.0, 0.0]];
        let mut x = 0.0;
        for d in kademeler {
            k.push([x, d.cap / 2.0]);
            x += d.boy;
            k.push([x, d.cap / 2.0]);
        }
        k.push([x, 0.0]);
        let e = self.eskiz(None, || {
            let c = self.cokgen(&k)?;
            let o = self.ham_ciz(|e| e.nesne("CreateCenterLine", vec![S(0.0), S(0.0), S(0.0), m(toplam), S(0.0), S(0.0)]))?;
            self.sifira(&[&c[0].nesne("GetStartPoint2", vec![])?], "sgCOINCIDENT")?;
            let (mut x, en_cap) = (0.0, kademeler.iter().map(|k| k.cap).fold(0.0, f64::max));
            for (i, d) in kademeler.iter().enumerate() {
                let ust = &c[1 + 2 * i];
                let orta = x + d.boy / 2.0;
                self.olcu(&[ust], [orta, en_cap / 2.0 + 8.0], d.boy)?;
                self.sec_hepsi(&[&o, ust])?;
                let g = self.doc().nesne("AddDimension2", vec![m(orta), m(-en_cap / 2.0 - 8.0), S(0.0)])?;
                g.ata("Diametric", M(true))?;
                self.olcu_dogrula(&g, d.cap)?;
                x += d.boy;
            }
            Ok(())
        })?;
        sec(&e, false, 0)?;
        let mut v = vec![M(true), M(true), M(false), M(false), M(false), M(false), T(0), T(0), S(2.0 * PI), S(0.0)];
        v.extend([M(false), M(false), S(0.0), S(0.0), T(0), S(0.0), S(0.0), M(true), M(false), M(true)]);
        self.m.ozellik.nesne("FeatureRevolve2", v).map(drop).map_err(|e| format!("Mil döndürülemedi. {e}"))
    }

    /// Eskizi secili yonde keser. `derin` None: boydan.
    fn kes(&self, e: &Nesne, derin: Option<f64>) -> Result<Nesne, String> {
        sec(e, false, 0)?;
        let (kosul, d) = uc_kosul(derin);
        let mut v = vec![M(true), M(false), M(false), T(kosul), T(0), m(d), S(0.0)];
        v.extend([M(false), M(false), M(false), M(false), S(0.0), S(0.0), M(false), M(false), M(false), M(false)]);
        v.extend([M(false), M(false), M(true), M(false), M(false), M(false), T(0), S(0.0), M(false), M(false)]);
        self.m.ozellik.nesne("FeatureCut4", v).map_err(|e| format!("Kesme yapılamadı. {e}"))
    }

    fn delik(&self, p: &Parca, d: &Delik) -> Is {
        let yuz = self.ust_yuz(p.govde.yukseklik())?;
        let merkezler = d.merkezler(&p.govde);
        if let Yer::Daire { cap, adet } = d.yer {
            // Tek delik + dairesel dizi: adet ve daire capi sonradan degistirilebilir.
            let e = self.eskiz(Some(&yuz), || {
                let o = self.daire([0.0, 0.0], cap)?;
                o.ata("ConstructionGeometry", M(true))?;
                self.sifira(&[&o.nesne("GetCenterPoint2", vec![])?], "sgCOINCIDENT")?;
                self.cap_olcusu(&o, [0.0, 0.0], cap)?;
                let c = self.daire(merkezler[0], d.cap)?;
                let n = c.nesne("GetCenterPoint2", vec![])?;
                self.iliski(&[&n, &o], "sgCOINCIDENT")?;
                self.sifira(&[&n], "sgHORIZONTALPOINTS2D")?;
                self.cap_olcusu(&c, merkezler[0], d.cap)
            })?;
            let kesme = self.kes(&e, d.kor())?;
            let duz = duzlemler(self.doc())?;
            self.doc().cagir("ClearSelection2", vec![M(true)])?;
            sec(&duz[1], false, 0)?;
            sec(&duz[2], true, 0)?;
            if !self.doc().mantik("InsertAxis2", vec![M(true)])? {
                return Err("Dizi ekseni kurulamadı.".into());
            }
            let eksen = self.son_ozellik()?;
            self.doc().cagir("ClearSelection2", vec![M(true)])?;
            sec(&eksen, false, 1)?;
            sec(&kesme, true, 4)?;
            let mut v = vec![T(adet as i32), S(2.0 * PI), M(false), Y("NULL"), M(false), M(true)];
            v.extend([M(false), M(false), M(false), M(false), T(1), S(0.0), Y("NULL"), M(false)]);
            self.m.ozellik.nesne("FeatureCircularPattern5", v).map_err(|e| format!("Delik dizisi kurulamadı. {e}"))?;
            sec(&eksen, false, 0)?;
            return self.doc().cagir("BlankRefGeom", vec![]).map(drop);
        }
        let e = self.eskiz(Some(&yuz), || {
            let c = merkezler.iter().map(|n| self.daire(*n, d.cap)).collect::<Result<Vec<_>, _>>()?;
            for n in &c[1..] {
                self.iliski(&[&c[0], n], "sgSAMELENGTH")?;
            }
            self.cap_olcusu(&c[0], merkezler[0], d.cap)?;
            let orta = c.iter().map(|c| c.nesne("GetCenterPoint2", vec![])).collect::<Result<Vec<_>, _>>()?;
            if let (Yer::Kose { kenardan }, Govde::Plaka { en, boy, .. }) = (&d.yer, &p.govde) {
                return self.kose_yerleri(&orta, &merkezler, *kenardan, *en, *boy, p.govde.yukseklik());
            }
            for (n, k) in orta.iter().zip(&merkezler) {
                self.yerlestir(n, *k)?;
            }
            Ok(())
        })?;
        self.kes(&e, d.kor()).map(drop)
    }

    /// Dort merkez bir dikdortgenin kosesi, ortasi sifirda; plaka kenarlarina iki olcu.
    /// Plaka boyu degisince delikler kenarla birlikte gider.
    fn kose_yerleri(&self, orta: &[Nesne], k: &[[f64; 2]], kenardan: f64, en: f64, boy: f64, z: f64) -> Is {
        for (a, b, tur) in [(0, 1, "sgHORIZONTALPOINTS2D"), (3, 2, "sgHORIZONTALPOINTS2D"), (0, 3, "sgVERTICALPOINTS2D"), (1, 2, "sgVERTICALPOINTS2D")] {
            self.iliski(&[&orta[a], &orta[b]], tur)?;
        }
        let g = self.ham_ciz(|e| e.nesne("CreateCenterLine", vec![m(k[0][0]), m(k[0][1]), S(0.0), m(k[2][0]), m(k[2][1]), S(0.0)]))?;
        self.iliski(&[&g.nesne("GetStartPoint2", vec![])?, &orta[0]], "sgCOINCIDENT")?;
        self.iliski(&[&g.nesne("GetEndPoint2", vec![])?, &orta[2]], "sgCOINCIDENT")?;
        self.sifira(&[&g], "sgATMIDDLE")?;
        let kenarlar = self.kenarlar()?;
        for (i, sinir, yer) in [(0, en / 2.0, [en / 2.0 - kenardan / 2.0, boy / 2.0 + 8.0]), (1, boy / 2.0, [en / 2.0 + 8.0, boy / 2.0 - kenardan / 2.0])] {
            let kenar = kenarlar
                .iter()
                .find(|(_, u)| matches!(u, Uc::Dogru(a, b) if [a, b].iter().all(|n| (n[i] - sinir).abs() < YAKIN && (n[2] - z).abs() < YAKIN)))
                .ok_or("Plaka kenarı bulunamadı.")?;
            self.sec_hepsi(&[&orta[2], &kenar.0])?;
            self.olcu_koy("AddDimension2", yer, kenardan)?;
        }
        Ok(())
    }

    fn govdesi(&self) -> Result<Nesne, String> {
        let mut g = self.doc().nesneler("GetBodies2", vec![T(0), M(false)])?;
        match g.len() {
            1 => Ok(g.remove(0)),
            n => Err(format!("Parçada tek gövde olmalıydı, {n} çıktı.")),
        }
    }

    /// Normali +Z olan, z = yukseklik'teki duz yuz.
    fn ust_yuz(&self, z: f64) -> Result<Nesne, String> {
        for y in self.govdesi()?.nesneler("GetFaces", vec![])? {
            let n = y.sayilar("Normal", vec![])?;
            if n.len() == 3 && n[2] > 0.999 {
                let k = y.sayilar("GetBox", vec![])?;
                if k.len() == 6 && (k[5] * 1000.0 - z).abs() < YAKIN {
                    return Ok(y);
                }
            }
        }
        Err("Parçanın üst yüzü bulunamadı.".into())
    }

    fn kenarlar(&self) -> Result<Vec<(Nesne, Uc)>, String> {
        let nokta = |n: &Nesne| -> Result<[f64; 3], String> {
            let k = n.sayilar("GetPoint", vec![])?;
            <[f64; 3]>::try_from(k).map(|k| k.map(|d| d * 1000.0)).map_err(|_| "Köşe noktası okunamadı.".into())
        };
        let mut o = vec![];
        for k in self.govdesi()?.nesneler("GetEdges", vec![])? {
            let uc = match (k.nesne_varsa("GetStartVertex", vec![])?, k.nesne_varsa("GetEndVertex", vec![])?) {
                (Some(a), Some(b)) => Uc::Dogru(nokta(&a)?, nokta(&b)?),
                _ => {
                    let e = k.nesne("GetCurve", vec![])?;
                    if !e.mantik("IsCircle", vec![])? {
                        continue;
                    }
                    let d = e.sayilar("CircleParams", vec![])?;
                    if d.len() < 7 {
                        continue;
                    }
                    Uc::Daire([d[0], d[1], d[2]].map(|d| d * 1000.0), 2000.0 * d[6])
                }
            };
            o.push((k, uc));
        }
        Ok(o)
    }

    fn dis_kenarlar(&self, p: &Parca, k: Kenar) -> Is {
        let z = p.govde.yukseklik();
        // Kenarin yukseklikteki yeri istenen uclardan biri mi.
        let ucta = |d: f64| (d - z).abs() < YAKIN || (k.hangi != Hangi::Ust && d.abs() < YAKIN);
        let dairede = |c: &[f64; 3], cap: f64, eksen: usize, istenen: &[f64]| {
            ucta(c[eksen])
                && (0..3).all(|i| i == eksen || c[i].abs() < YAKIN)
                && istenen.iter().any(|d| (d - cap).abs() < YAKIN)
        };
        let uc = if k.hangi == Hangi::Ust { 1 } else { 2 };
        let (adet, secen): (usize, Box<dyn Fn(&Uc) -> bool>) = match &p.govde {
            Govde::Plaka { en, boy, .. } => {
                let (en, boy) = (*en, *boy);
                let dista = move |n: &[f64; 3]| (n[0].abs() - en / 2.0).abs() < YAKIN || (n[1].abs() - boy / 2.0).abs() < YAKIN;
                let yuvarlak = p.kose_radyus.is_some();
                let adet = match (yuvarlak, k.hangi) {
                    (true, _) => 8 * uc,
                    (false, Hangi::Ust) => 4,
                    _ => 12,
                };
                (adet, Box::new(move |u| matches!(u, Uc::Dogru(a, b) if dista(a) && dista(b)
                    && ((ucta(a[2]) && ucta(b[2]) && (a[2] - b[2]).abs() < YAKIN) || (!yuvarlak && k.hangi == Hangi::Tum)))))
            }
            Govde::Silindir { cap, .. } => {
                let c = [*cap];
                (uc, Box::new(move |u| matches!(u, Uc::Daire(o, d) if dairede(o, *d, 2, &c))))
            }
            Govde::Boru { dis_cap, ic_cap, et, .. } => {
                let c = [*dis_cap, Govde::boru_ic(*dis_cap, *ic_cap, *et)];
                (2 * uc, Box::new(move |u| matches!(u, Uc::Daire(o, d) if dairede(o, *d, 2, &c))))
            }
            Govde::Mil { kademeler } => {
                let (ilk, son) = (kademeler[0].cap, kademeler[kademeler.len() - 1].cap);
                (2, Box::new(move |u| matches!(u, Uc::Daire(o, d)
                    if dairede(o, *d, 0, &[if o[0].abs() < YAKIN { ilk } else { son }]))))
            }
            Govde::LProfil { .. } => return Err("L profilde pah/yuvarlama çizilemiyor.".into()),
        };
        let secilen: Vec<Nesne> = self.kenarlar()?.into_iter().filter(|(_, u)| secen(u)).map(|(n, _)| n).collect();
        self.kenar_isle(&secilen, adet, k.tip, k.olcu)
    }

    fn kenar_isle(&self, k: &[Nesne], adet: usize, tip: KenarTip, olcu: f64) -> Is {
        if k.len() != adet {
            return Err(format!("{adet} kenar beklenirken {} bulundu.", k.len()));
        }
        self.doc().cagir("ClearSelection2", vec![M(true)])?;
        for (i, k) in k.iter().enumerate() {
            sec(k, i > 0, 1)?;
        }
        let o = &self.m.ozellik;
        match tip {
            // 195: teget ilerle + tek yaricap + kenarlara bagla + ozellikleri koru.
            KenarTip::Yuvarlama => o.nesne(
                "FeatureFillet3",
                vec![T(195), m(olcu), S(0.0), S(0.0), T(0), T(0), T(0), Bos, Bos, Bos, Bos, Bos, Bos, Bos],
            ),
            // 4: teget ilerle; 1: aci-mesafe.
            KenarTip::Pah => o.nesne(
                "InsertFeatureChamfer",
                vec![T(4), T(1), m(olcu), S(PI / 4.0), S(0.0), S(0.0), S(0.0), S(0.0)],
            ),
        }
        .map(drop)
        .map_err(|e| format!("Pah/yuvarlama yapılamadı. {e}"))
    }

    fn olc(&self) -> Result<Sonuc, String> {
        let g = self.govdesi()?;
        let k = g.sayilar("GetMassProperties", vec![S(1.0)])?;
        if k.len() < 4 {
            return Err("Kütle özellikleri okunamadı.".into());
        }
        // GetPartBox yaklasiktir; uc noktalar kesin.
        let uc = |yon: [f64; 3]| -> Result<[f64; 3], String> {
            let [mut x, mut y, mut z] = [f64::NAN; 3];
            let v = vec![S(yon[0]), S(yon[1]), S(yon[2]), Cikis(&mut x), Cikis(&mut y), Cikis(&mut z)];
            g.cagir("GetExtremePoint", v)?;
            Ok([x, y, z].map(|d| d * 1000.0))
        };
        let (mut alt, mut ust) = ([0.0; 3], [0.0; 3]);
        for i in 0..3 {
            let mut yon = [0.0; 3];
            yon[i] = 1.0;
            ust[i] = uc(yon)?[i];
            yon[i] = -1.0;
            alt[i] = uc(yon)?[i];
        }
        Ok(Sonuc {
            baslik: self.belge.baslik.clone(),
            hacim: k[3] * 1e9,
            alt,
            ust,
            merkez: [k[0] * 1000.0, k[1] * 1000.0],
            gevsek: self.gevsek.take(),
            kimlik: Kimlik::default(),
            eski_kapandi: None,
        })
    }
}

/// Kenarin geometrisi (mm).
enum Uc {
    /// Uc noktalari olan kenar (dogru ya da yay).
    Dogru([f64; 3], [f64; 3]),
    /// Tam daire: merkez, cap.
    Daire([f64; 3], f64),
}

#[cfg(test)]
mod testler {
    use super::super::parca::{dogrula, json_oku, ozet, s};
    use super::super::{ciz_ile, kaydet, kilit, rapor, tarif, Hafiza, Tur};
    use super::*;

    fn cizdir(p: &Parca, iptal: &dyn Fn() -> bool, durum: &dyn Fn(&str)) -> Result<Sonuc, String> {
        SolidWorks.cizdir(p, None, iptal, durum)
    }

    const PARCALAR: &[&str] = &[
        "100x60x10 plaka, köşelerde 4 tane 8 mm delik, kenardan 10 mm, köşeler R5",
        "çap 40 boy 100 silindir",
        r#"{"govde":{"tip":"l_profil","yatay":50,"dikey":40,"et":5,"boy":120}}"#,
        r#"{"govde":{"tip":"boru","dis_cap":60,"ic_cap":null,"et":5,"boy":80}}"#,
        r#"{"govde":{"tip":"mil","kademeler":[{"cap":20,"boy":30},{"cap":35,"boy":50},{"cap":25,"boy":20.5}]}}"#,
        r#"{"govde":{"tip":"plaka","en":80,"boy":50,"kalinlik":20},"cepler":[{"en":40,"boy":20,"derinlik":8,"x":10,"y":-5}]}"#,
        // Flans: dairesel dizi + pah.
        r#"{"govde":{"tip":"boru","dis_cap":120,"ic_cap":40,"boy":12},"kenar":{"tip":"pah","olcu":1,"hangi":"tum"},
            "delikler":[{"cap":9,"derinlik":"boydan","yer":{"tip":"daire","cap":90,"adet":6}}]}"#,
        r#"{"govde":{"tip":"plaka","en":60,"boy":40,"kalinlik":15},"kenar":{"tip":"pah","olcu":2,"hangi":"tum"}}"#,
        r#"{"govde":{"tip":"plaka","en":60,"boy":40,"kalinlik":15},"kenar":{"tip":"yuvarlama","olcu":3,"hangi":"tum"}}"#,
        r#"{"govde":{"tip":"plaka","en":60,"boy":40,"kalinlik":15},"kenar":{"tip":"yuvarlama","olcu":2,"hangi":"ust"}}"#,
        r#"{"govde":{"tip":"plaka","en":90,"boy":60,"kalinlik":12},"kose_radyus":8,"kenar":{"tip":"pah","olcu":1.5,"hangi":"ust"},
            "delikler":[{"cap":6,"derinlik":7,"yer":{"tip":"noktalar","noktalar":[[-20,0],[20,15],[30,-12.5]]}}],
            "cepler":[{"en":20,"boy":30,"derinlik":4}]}"#,
        // Boydan boya kanal, icinde boydan delik.
        r#"{"govde":{"tip":"plaka","en":100,"boy":40,"kalinlik":20},"cepler":[{"en":100,"boy":12,"derinlik":6}],
            "delikler":[{"cap":8,"derinlik":"boydan","yer":{"tip":"merkez"}}]}"#,
        r#"{"govde":{"tip":"mil","kademeler":[{"cap":20,"boy":30},{"cap":30,"boy":40}]},"kenar":{"tip":"pah","olcu":1,"hangi":"uclar"}}"#,
        r#"{"govde":{"tip":"silindir","cap":30,"boy":10},"kenar":{"tip":"yuvarlama","olcu":2,"hangi":"ust"},
            "delikler":[{"cap":10,"derinlik":5,"yer":{"tip":"merkez"}}]}"#,
        // Uc boyutlar ve kalabalik diziler.
        "3x2x0.5 plaka, köşelerde 4 tane 0.4 mm delik, kenardan 0.5 mm, köşeler R0.3",
        "4000x2000x20 plaka, köşelerde 4 tane 50 mm delik, kenardan 100 mm, köşeler R80",
        r#"{"govde":{"tip":"silindir","cap":200,"boy":15},"delikler":[{"cap":10,"derinlik":"boydan","yer":{"tip":"daire","cap":160,"adet":24}},
            {"cap":20,"derinlik":10,"yer":{"tip":"noktalar","noktalar":[[0,0],[30,0],[-30,0],[0,30],[0,-30],[30,30],[-30,-30]]}}]}"#,
    ];

    /// Gercek SolidWorks ister: `cargo test ... gercek_cizimler -- --ignored --nocapture`.
    /// SolidWorks'e gitmez: takilan cagri kullaniciyi suresinden cok bekletmez.
    #[test]
    fn takilan_adim_kisa_surede_birakilir() {
        let bas = Instant::now();
        let r = yurut(Duration::from_millis(300), &|| false, &|_| {}, |_, _| {
            std::thread::sleep(Duration::from_millis(1500));
            Ok(())
        });
        assert!(r.unwrap_err().contains("yanıt vermiyor") && bas.elapsed() < Duration::from_millis(1200));
        // Geride kalan cagri bitmeden ikincisi baslamaz.
        assert!(yurut(ADIM_SURE, &|| false, &|_| {}, |_, _| Ok(())).unwrap_err().contains("sürüyor"));
        while SURUYOR.load(Ordering::Acquire) {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(yurut(ADIM_SURE, &|| false, &|_| {}, |_, _| Ok(7)), Ok(7));
    }

    /// CIZ_NO: yalniz o parcalar (virgullu), CIZ_RESIM: SaveBMP klasoru.
    #[test]
    #[ignore = "SolidWorks acar ve yeni belgelerde cizer"]
    fn gercek_cizimler() {
        let _com = Com::ac().unwrap();
        let bizim = Nesne::etkin(PROGID).unwrap().is_none();
        let secim: Option<Vec<usize>> = std::env::var("CIZ_NO").ok().map(|n| n.split(',').map(|n| n.parse().unwrap()).collect());
        let mut hatali = vec![];
        for (i, t) in PARCALAR.iter().enumerate().filter(|(i, _)| secim.as_ref().is_none_or(|s| s.contains(i))) {
            let p = if t.starts_with('{') { json_oku(t).unwrap() } else { tarif::yerel(t).unwrap().unwrap() };
            dogrula(&p).unwrap();
            let b = beklenen(&p);
            let bas = Instant::now();
            let r = match cizdir(&p, &|| false, &|_| {}) {
                Ok(r) => r,
                Err(e) => {
                    println!("{i} | {} | HATA {e}", ozet(&p));
                    hatali.push(i);
                    continue;
                }
            };
            let boy = [0, 1, 2].map(|i| s(r.ust[i] - r.alt[i])).join("×");
            let fark = farklar(&b, &r);
            println!(
                "{i} | {} | beklenen {} | okunan {} | kutu {boy} | gevsek {:?} | fark {fark:?} | {:.1} sn",
                ozet(&p), s(b.hacim), s(r.hacim), r.gevsek, bas.elapsed().as_secs_f32()
            );
            if i == 0 {
                println!("{:?}", rapor(&p, &r));
            }
            if !fark.is_empty() || !r.gevsek.is_empty() {
                hatali.push(i);
            }
            let app = Nesne::etkin(PROGID).unwrap().unwrap();
            let doc = app.nesne("ActiveDoc", vec![]).unwrap();
            assert_eq!(doc.metin("GetTitle", vec![]).unwrap(), r.baslik);
            if let Ok(k) = std::env::var("CIZ_RESIM") {
                doc.cagir("SaveBMP", vec![Y(&format!("{k}\\parca{i}.bmp")), T(1000), T(700)]).unwrap();
            }
            Belge { app: &app, doc, baslik: r.baslik }.kapat().unwrap();
        }
        if let Some(app) = Nesne::etkin(PROGID).unwrap() {
            println!("ayar 10 = {}, acik belge = {}", app.mantik("GetUserPreferenceToggle", vec![T(INPUT_DIM_VAL)]).unwrap(),
                app.sayi("GetDocumentCount", vec![]).unwrap());
            if (bizim && std::env::var_os("CIZ_ACIK").is_none()) || std::env::var_os("CIZ_KAPAT").is_some() {
                app.cagir("ExitApp", vec![]).unwrap();
            }
        }
        assert!(hatali.is_empty(), "tutmayanlar: {hatali:?}");
    }

    /// Duzenle, geri al, kaydet: dokunulmamis eski belge kapanir, kullanicinin degistirdigi acik kalir.
    /// Acik montaj ya da teknik resim olmamali.
    #[test]
    #[ignore = "SolidWorks acar ve yeni belgelerde cizer"]
    fn gercek_duzenle_geri_al_kaydet() {
        let _com = Com::ac().unwrap();
        let bizim = Nesne::etkin(PROGID).unwrap().is_none();
        let app = baglan(&AtomicBool::new(false), &channel().0).unwrap();
        let adet = || app.sayi("GetDocumentCount", vec![]).unwrap();
        // Kullanicinin acik baska belgesi: hic degismemeli, one de gecmemeli.
        let baska = Belge::yeni(&app).unwrap();
        let baska_iz = imza(&baska.doc).unwrap();
        let ilk = adet();
        let h = Mutex::new(Hafiza::bos());
        let de = |t: &str| {
            let bas = Instant::now();
            let r = ciz_ile(&h, &SolidWorks, t, &|_| panic!("model"), &|_| panic!("onay"), &|| false, &|_| {});
            println!("{t} -> {r:?} | {:.1} sn", bas.elapsed().as_secs_f32());
            let onde = app.nesne("ActiveDoc", vec![]).unwrap().metin("GetTitle", vec![]).unwrap();
            assert_eq!(onde, kilit(&h).belge.baslik, "{t}: çizilen parça önde değil");
            r.unwrap()
        };
        de("100'e 60, 10 kalınlıkta plaka");
        // Hangi alan okunamiyorsa burada gorunur.
        println!("imza {:?}", imza(&app.nesne("ActiveDoc", vec![]).unwrap()).unwrap());
        assert!(kilit(&h).belge.surec != 0 && kilit(&h).belge.imza.is_some());
        for t in ["ortasına 8'lik delik aç", "köşelere 6 mm delik, kenardan 10", "üst kenarlara 1 pah",
            "delikleri 7 yap ve kalınlığını 11 yap, köşeleri 5 yuvarla", "geri al"] {
            assert!(!de(t).contains("açık bıraktım"), "{t}");
            assert_eq!(adet(), ilk + 1.0, "{t}");
        }

        let klasor = std::env::temp_dir().join(format!("ajan-cizim-{}", std::process::id()));
        let yaz = |tur| {
            let p = kilit(&h).adimlar.last().unwrap().clone();
            let b = kilit(&h).belge.clone();
            println!("{}", kaydet(&h, &SolidWorks, &p, &b, tur, &klasor, &|| false).unwrap());
        };
        yaz(Tur::Stl);
        yaz(Tur::Stl);
        yaz(Tur::Step);
        assert_eq!(std::fs::read_dir(&klasor).unwrap().count(), 3);

        // Disa aktarma belgeyi degistirmez; kullanicinin ekledigi ozellik degistirir.
        assert!(!de("kalınlığını 12 yap").contains("açık bıraktım"));
        let doc = app.nesne("ActiveDoc", vec![]).unwrap();
        doc.nesne("SketchManager", vec![]).unwrap().cagir("Insert3DSketch", vec![M(true)]).unwrap();
        println!("degisen {:?}", imza(&doc));
        assert_ne!(imza(&doc).ok(), kilit(&h).belge.imza, "3B eskiz eklenmedi");
        let degisen = Belge { app: &app, baslik: kilit(&h).belge.baslik.clone(), doc };
        assert!(de("kalınlığını 14 yap").contains("açık bıraktım"));
        assert_eq!(adet(), ilk + 2.0);
        degisen.kapat().unwrap();

        // Kaydedilen parca duzenlenince acik kalir.
        yaz(Tur::Parca);
        let kayitli = kilit(&h).belge.clone();
        assert!(!kayitli.yol.is_empty());
        assert!(de("kalınlığını 16 yap").contains("açık bıraktım"));
        app.cagir("CloseDoc", vec![Y(&kayitli.baslik)]).unwrap();
        let son = kilit(&h).belge.clone();
        assert!(dokunulmamisi_kapat(&app, &son));
        assert_eq!(adet(), ilk);
        assert_eq!(imza(&baska.doc).unwrap(), baska_iz);
        baska.kapat().unwrap();
        std::fs::remove_dir_all(&klasor).unwrap();
        if bizim {
            app.cagir("ExitApp", vec![]).unwrap();
        }
    }

    /// Temel adimlar: yeni belgeler, duzlem, eskiz, araclar. Yalniz bu testin actigi belgeler kapatilir.
    #[test]
    #[ignore = "SolidWorks acar, yeni belgelerde eskiz acar"]
    fn gercek_temel_adimlar() {
        let _com = Com::ac().unwrap();
        let bizim = Nesne::etkin(PROGID).unwrap().is_none();
        let yap = |m: &str| {
            let (a, _) = super::super::adim::coz(m).unwrap_or_else(|| panic!("{m}"));
            let bas = Instant::now();
            let r = SolidWorks.adim(a, &|| false, &|_| {});
            println!("{m} -> {r:?} | {:.2} sn", bas.elapsed().as_secs_f32());
            r
        };
        if bizim {
            assert!(yap("sketch aç").unwrap_err().contains("açık değil"));
            assert!(Nesne::etkin(PROGID).unwrap().is_none());
        }
        let app = baglan(&AtomicBool::new(false), &channel().0).unwrap();
        let adet = || app.sayi("GetDocumentCount", vec![]).unwrap();
        let ilk = adet();
        let etkin = |tur: f64| {
            let doc = app.nesne("ActiveDoc", vec![]).unwrap();
            assert_eq!(doc.sayi("GetType", vec![]).unwrap(), tur);
            Belge { app: &app, baslik: doc.metin("GetTitle", vec![]).unwrap(), doc }
        };
        let eskizde = |b: &Belge| b.doc.nesne("SketchManager", vec![]).unwrap().nesne_varsa("ActiveSketch", vec![]).unwrap().is_some();
        // Secili duzlemin agactaki adi.
        let secili = |b: &Belge| {
            let s = b.doc.nesne("SelectionManager", vec![]).unwrap();
            assert_eq!(s.sayi("GetSelectedObjectCount2", vec![T(-1)]).unwrap(), 1.0);
            s.nesne("GetSelectedObject6", vec![T(1), T(-1)]).unwrap().metin("Name", vec![]).unwrap()
        };

        yap("yeni parça aç").unwrap();
        let parca = etkin(1.0);
        assert!(yap("sketch'i bitir").is_err());
        assert!(yap("çizgi aracını seç").unwrap_err().contains("eskiz"));
        parca.doc.cagir("ClearSelection2", vec![M(true)]).unwrap();
        assert_eq!(yap("sketch aç").unwrap_err(), HANGI_DUZLEM);
        let adlar: Vec<String> = duzlemler(&parca.doc).unwrap().iter().map(|d| d.metin("Name", vec![]).unwrap()).collect();
        println!("duzlemler {adlar:?}");
        for (i, m) in ["ön düzlemi seç", "üst düzlemi seç", "sağ düzlemi seç"].into_iter().enumerate() {
            yap(m).unwrap();
            assert_eq!(secili(&parca), adlar[i], "{m}");
        }
        // Secili duzlemde acilir.
        yap("sketch aç").unwrap();
        assert!(eskizde(&parca));
        assert!(yap("ön düzlemde sketch aç").unwrap_err().contains("Zaten") && eskizde(&parca));
        for m in ["çizgi aracını seç", "line'a geç", "daire aracını seç", "dikdörtgen aracını seç", "yay aracını seç"] {
            yap(m).unwrap();
            let (Adim::Arac(a), _) = super::super::adim::coz(m).unwrap() else { panic!("{m}") };
            assert_eq!(etkin_komut(&app).unwrap(), Some(arac_komutu(a)), "{m}");
            // Secili kalir, kendiliginden kapanmaz.
            std::thread::sleep(Duration::from_millis(1500));
            assert_eq!(etkin_komut(&app).unwrap(), Some(arac_komutu(a)), "{m}");
        }
        // Arac secmek bir sey cizmez.
        let e = parca.doc.nesne("SketchManager", vec![]).unwrap().nesne("ActiveSketch", vec![]).unwrap();
        assert!(e.nesneler("GetSketchSegments", vec![]).unwrap().is_empty());
        yap("sketch'i bitir").unwrap();
        assert!(!eskizde(&parca));
        for m in ["ön düzlemde sketch aç", "sketch'ten çık"] {
            yap(m).unwrap();
        }

        yap("yeni montaj aç").unwrap();
        let montaj = etkin(2.0);
        yap("üst düzlemi seç").unwrap();
        yap("yeni teknik resim aç").unwrap();
        let resim = etkin(3.0);
        assert!(yap("ön düzlemi seç").is_err());
        assert_eq!(adet(), ilk + 3.0);
        for b in [&resim, &montaj, &parca] {
            b.kapat().unwrap();
        }
        assert_eq!(adet(), ilk);
        if bizim {
            app.cagir("ExitApp", vec![]).unwrap();
        }
    }

    /// Acik baska belge varken iptal: yalniz bizim yarim belge kapanir, ayar geri gelir.
    /// Ayrica plaka eni degisince kose delikleri kenarla birlikte gider.
    #[test]
    #[ignore = "SolidWorks acar ve yeni belgelerde cizer"]
    fn gercek_iptal_ve_duzenleme() {
        let _com = Com::ac().unwrap();
        let bizim = Nesne::etkin(PROGID).unwrap().is_none();
        let app = baglan(&AtomicBool::new(false), &channel().0).unwrap();
        let ayar = || app.mantik("GetUserPreferenceToggle", vec![T(INPUT_DIM_VAL)]).unwrap();
        let adet = || app.sayi("GetDocumentCount", vec![]).unwrap();
        let (ilk_ayar, ilk_adet) = (ayar(), adet());
        let baska = Belge::yeni(&app).unwrap();
        let p = tarif::yerel(PARCALAR[0]).unwrap().unwrap();

        let sayac = std::cell::Cell::new(0);
        let r = cizdir(&p, &|| sayac.get() >= 2, &|_| sayac.set(sayac.get() + 1));
        assert_eq!(r.unwrap_err(), IPTAL);
        assert_eq!((ayar(), adet()), (ilk_ayar, ilk_adet + 1.0));
        assert_eq!(baska.doc.metin("GetTitle", vec![]).unwrap(), baska.baslik);

        let r = cizdir(&p, &|| false, &|_| {}).unwrap();
        let doc = app.nesne("ActiveDoc", vec![]).unwrap();
        assert_eq!(doc.metin("GetTitle", vec![]).unwrap(), r.baslik);
        let belge = Belge { app: &app, doc, baslik: r.baslik };
        let (gonder, _al) = channel();
        let dur = AtomicBool::new(false);
        let c = Cizici { belge: &belge, dur: &dur, gonder: &gonder, m: Moduller::al(&belge.doc).unwrap(), gevsek: Default::default() };
        // Ilk eskizin 100 mm'lik olcusu 140 olsun.
        let mut f = belge.doc.nesne("FirstFeature", vec![]).unwrap();
        while f.metin("GetTypeName2", vec![]).unwrap() != "ProfileFeature" {
            f = match f.nesne_varsa("GetFirstSubFeature", vec![]).unwrap() {
                Some(a) if a.metin("GetTypeName2", vec![]).unwrap() == "ProfileFeature" => a,
                _ => f.nesne("GetNextFeature", vec![]).unwrap(),
            };
        }
        let mut g = f.nesne("GetFirstDisplayDimension", vec![]).unwrap();
        let en = loop {
            let d = g.nesne("GetDimension2", vec![T(0)]).unwrap();
            if (d.sayi("SystemValue", vec![]).unwrap() - 0.1).abs() < 1e-9 {
                break d;
            }
            g = f.nesne("GetNextDisplayDimension", vec![super::super::com::Arg::N(&g)]).unwrap();
        };
        en.ata("SystemValue", S(0.14)).unwrap();
        belge.doc.cagir("ForceRebuild3", vec![M(false)]).unwrap();
        let x: Vec<f64> = c.kenarlar().unwrap().iter().filter_map(|(_, u)| if let Uc::Daire(o, _) = u { Some(o[0]) } else { None }).collect();
        println!("en 140: kutu {:?}, delik x {x:?}", c.olc().unwrap().ust);
        assert_eq!(x.len(), 8);
        assert!(x.iter().all(|x| (x.abs() - 60.0).abs() < YAKIN));

        belge.kapat().unwrap();
        baska.kapat().unwrap();
        assert_eq!((ayar(), adet()), (ilk_ayar, ilk_adet));
        if bizim {
            app.cagir("ExitApp", vec![]).unwrap();
        }
    }
}
