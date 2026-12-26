//! Ajan'in kendi profiliyle calisan tarayicinin surucusu. Risk ve onay `motor::dis`tedir; burada yalniz
//! okuma, canli dogrulama ve onaylanan girdinin gonderilmesi var. Cerceve (iframe) icleri desteklenmez.
use super::alan::{gizli_deger, gizli_mi, kart_alani, kart_no_mu, Alan};
use super::cdp::{Cdp, Hata, Sonuc};
use super::surec::{self, Surec};
use crate::kilit::TekOrnek;
use motor::dis::{Bakis, Girdi, Hedef, Iz, Kes, IPTAL, Neye, Oge, SayfaBilgi, Sekme, Tarayici};
use ortak::*;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const SAYFA_JS: &str = include_str!("sayfa.js");
const CEVAP: Duration = Duration::from_secs(6);
const ACILIS: Duration = Duration::from_secs(20);
const GEZINME: Duration = Duration::from_secs(20);
const KAPANIS: Duration = Duration::from_secs(4);
const EN_COK_OGE: usize = 150;
const EN_COK_YAZI: usize = 8000;
/// Bir seferde gonderilen karakter; arada durdurma ve odak denetlenir.
const PARCA: usize = 200;
const PROFIL_KILIDI: &str = if cfg!(windows) { r"Local\AjanTarayici" } else { "ajan_tarayici" };

fn eski<T>(s: &str) -> Result<T> {
    Err(Error::Stale(s.into()))
}

/// `https://a.com:8443/x?y#z` -> ("a.com", "https://a.com:8443/x")
fn adres_parcala(url: &str) -> Option<(String, String)> {
    let (sema, kalan) = url.split_once("://")?;
    if !sema.eq_ignore_ascii_case("http") && !sema.eq_ignore_ascii_case("https") {
        return None;
    }
    let son = kalan.find(['/', '?', '#']).unwrap_or(kalan.len());
    let yetkili = kalan[..son].rsplit('@').next()?;
    let host = match yetkili.strip_prefix('[') {
        Some(v6) => v6.split(']').next()?,
        None => yetkili.split(':').next()?,
    };
    let yol = kalan[son..].split(['?', '#']).next()?;
    (!host.is_empty()).then(|| (host.to_ascii_lowercase(), format!("{sema}://{yetkili}{yol}")))
}

/// Son bakis: ogeler sayfanin yalitilmis dunyasinda `liste`de durur, `anahtar` o dunyayi tanir.
struct Anlik {
    id: u64,
    hedef: String,
    dunya: i64,
    anahtar: String,
    yer: String,
    kimlikler: Vec<String>,
    /// Gorulen ogelerin ve yazilarin ozeti.
    ozet: u64,
}

fn ozet(x: impl std::hash::Hash) -> u64 {
    use std::hash::{DefaultHasher, Hasher};
    let mut h = DefaultHasher::new();
    x.hash(&mut h);
    h.finish()
}

/// "(3) WhatsApp" ile "WhatsApp" ayni sayfadir: sayac ve saat degisimi onayi bozmasin.
fn baslik_ozu(s: &str) -> String {
    s.chars().filter(|c| c.is_alphabetic()).flat_map(char::to_lowercase).collect()
}

struct Acik {
    cdp: Arc<Cdp>,
    surec: Option<Surec>,
    exe: String,
    pid: u32,
    /// Numaralar sekme kapanana dek degismesin diye gorulme sirasi.
    sira: Vec<String>,
    secili: Option<String>,
    oturumlar: HashMap<String, String>,
    anlik: Option<Arc<Anlik>>,
    /// sekme -> (dunya, anahtar): ayni belgede yeniden kurulmaz, gizli gorulmus alanlar unutulmaz.
    dunyalar: HashMap<String, (i64, String)>,
    /// Dosya secme penceresinin engellendigi oturum.
    dosya_engeli: Option<String>,
    _kilit: Option<TekOrnek>,
}

pub struct AjanTarayici {
    profil: PathBuf,
    kilit_adi: String,
    gorunmez: bool,
    ic: Mutex<Option<Acik>>,
    sayac: AtomicU64,
    kapaniyor: AtomicBool,
    /// Form ozetlerinin tuzu.
    tuz: u32,
}

/// Bir isin elindekiler.
#[derive(Clone)]
struct Is {
    cdp: Arc<Cdp>,
    hedef: String,
    oturum: String,
    exe: String,
    pid: u32,
}
impl Is {
    fn cagir(&self, y: &str, p: Value, kes: Kes) -> Sonuc<Value> {
        self.cdp.cagir(Some(&self.oturum), y, p, CEVAP, kes)
    }

    fn degerlendir(&self, dunya: i64, ifade: String, kes: Kes) -> Sonuc<Value> {
        let p = json!({"expression": ifade, "contextId": dunya, "returnByValue": true, "timeout": 4000});
        let r = self.cagir("Runtime.evaluate", p, kes)?;
        if let Some(e) = r.get("exceptionDetails") {
            let m = e["exception"]["description"].as_str().or(e["text"].as_str()).unwrap_or("betik hatası");
            return Err(Hata::Yanit(format!("sayfa okunamadı: {}", m.chars().take(160).collect::<String>())));
        }
        Ok(r["result"]["value"].clone())
    }

    fn dunya(&self, kes: Kes) -> Sonuc<i64> {
        let r = self.cagir("Page.createIsolatedWorld", json!({"frameId": self.hedef, "worldName": "ajan"}), kes)?;
        r["executionContextId"].as_i64().ok_or_else(|| Hata::Yanit("sayfa okunamadı".into()))
    }

    /// Bakisin dunyasinda `islem` cagirir. Sayfa degistiyse o dunya yoktur ya da anahtari tanimaz.
    fn sor(&self, a: &Anlik, islem: &str, kes: Kes) -> Result<Value> {
        let ifade = format!("(k=>k?{{v:k.{islem}}}:null)(globalThis[{}])", json!(a.anahtar));
        match self.degerlendir(a.dunya, ifade, kes) {
            Ok(v) if v.is_object() => Ok(v["v"].clone()),
            Ok(_) => eski("sayfa değişti"),
            Err(Hata::Yanit(s)) if s.contains("context") => eski("sayfa değişti"),
            Err(h) => Err(h.into()),
        }
    }
}

fn metin(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_string()
}

impl AjanTarayici {
    pub fn varsayilan() -> Self {
        let kok = crate::veri_klasoru_yolu().unwrap_or_else(std::env::temp_dir);
        Self::yeni(kok.join("Ajan").join("tarayici-profil"), PROFIL_KILIDI.into(), false)
    }

    pub fn yeni(profil: PathBuf, kilit_adi: String, gorunmez: bool) -> Self {
        AjanTarayici { profil, kilit_adi, gorunmez, ic: Mutex::new(None), sayac: AtomicU64::new(0), kapaniyor: AtomicBool::new(false), tuz: rastgele() as u32 }
    }

    fn kilit(&self) -> MutexGuard<'_, Option<Acik>> {
        self.ic.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Kopmus baglantinin artigini (surec, profil kilidi) birakir.
    fn supur(ic: &mut Option<Acik>) {
        if ic.as_ref().is_some_and(|a| a.cdp.koptu()) {
            *ic = None;
        }
    }

    fn baslat(&self, kes: Kes) -> Result<()> {
        let mut ic = self.kilit();
        Self::supur(&mut ic);
        if ic.is_some() {
            return Ok(());
        }
        kes()?;
        if self.kapaniyor.load(Ordering::SeqCst) {
            return Err(Error::Blocked("Ajan tarayıcısı şu an kapanıyor; birkaç saniye sonra yeniden dene".into()));
        }
        let exe = surec::bul().ok_or_else(|| Error::NotFound("Chrome ya da Edge bulunamadı".into()))?;
        let mesgul = || Error::Blocked("Ajan tarayıcısı başka bir Ajan sürecinde açık; işi o pencereden iste ya da orada kapat".into());
        let kilit = TekOrnek::al(&self.kilit_adi).ok_or_else(mesgul)?;
        std::fs::create_dir_all(&self.profil).map_err(|e| Error::Os(format!("tarayıcı profili açılamadı: {e}")))?;
        let (surec, oku, yaz) = surec::baslat(&exe, &surec::secenekler(&self.profil, self.gorunmez))
            .map_err(|e| Error::Os(format!("tarayıcı başlatılamadı: {e}")))?;
        let cdp = Cdp::yeni(oku, yaz).map_err(|e| Error::Os(e.to_string()))?;
        let ad = exe.file_name().map(|s| s.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        let pid = surec.pid;
        let acik = Self::kur(cdp, Some(surec), ad, pid, Some(kilit), kes)?;
        *ic = Some(acik);
        Ok(())
    }

    fn kur(cdp: Cdp, surec: Option<Surec>, exe: String, pid: u32, kilit: Option<TekOrnek>, kes: Kes) -> Result<Acik> {
        // Bu surumde indirme yok: sayfa tiklamayla dosya birakamasin.
        cdp.cagir(None, "Browser.setDownloadBehavior", json!({"behavior": "deny"}), ACILIS, kes).map_err(|h| match h {
            Hata::Koptu => Error::Blocked("tarayıcı açılamadı; Ajan profili başka bir pencerede açık olabilir, onu kapat".into()),
            h => h.into(),
        })?;
        Ok(Acik {
            cdp: Arc::new(cdp),
            surec,
            exe,
            pid,
            sira: vec![],
            secili: None,
            oturumlar: HashMap::new(),
            anlik: None,
            dunyalar: HashMap::new(),
            dosya_engeli: None,
            _kilit: kilit,
        })
    }

    fn cdp(&self) -> Result<Arc<Cdp>> {
        let mut ic = self.kilit();
        Self::supur(&mut ic);
        ic.as_ref().map(|a| a.cdp.clone()).ok_or_else(|| Hata::Koptu.into())
    }

    fn acik_ta<T>(&self, f: impl FnOnce(&mut Acik) -> T) -> Result<T> {
        self.kilit().as_mut().map(f).ok_or_else(|| Hata::Koptu.into())
    }

    /// Acik sekmeler: (kimlik, baslik, adres), kalici sirada.
    fn hedefler(&self, kes: Kes) -> Result<Vec<(String, String, String)>> {
        let r = self.cdp()?.cagir(None, "Target.getTargets", json!({}), CEVAP, kes)?;
        let bos = vec![];
        let v: HashMap<String, (String, String)> = r["targetInfos"]
            .as_array()
            .unwrap_or(&bos)
            .iter()
            .filter(|t| t["type"] == "page" && !metin(&t["url"]).starts_with("devtools:"))
            .map(|t| (metin(&t["targetId"]), (metin(&t["title"]), metin(&t["url"]))))
            .collect();
        self.acik_ta(|a| {
            a.sira.retain(|s| v.contains_key(s));
            a.dunyalar.retain(|s, _| v.contains_key(s));
            let mut yeni: Vec<_> = v.keys().filter(|k| !a.sira.contains(k)).cloned().collect();
            yeni.sort();
            a.sira.extend(yeni);
            if a.secili.as_ref().is_some_and(|s| !v.contains_key(s)) {
                a.secili = None;
            }
            a.sira.iter().map(|k| (k.clone(), v[k].0.clone(), v[k].1.clone())).collect()
        })
    }

    fn bagla(&self, hedef: &str, kes: Kes) -> Result<Is> {
        let cdp = self.cdp()?;
        let (var, exe, pid) = self.acik_ta(|a| (a.oturumlar.get(hedef).cloned(), a.exe.clone(), a.pid))?;
        let is = |oturum| Is { cdp: cdp.clone(), hedef: hedef.into(), oturum, exe: exe.clone(), pid };
        if let Some(o) = var.filter(|o| !cdp.ayrildi(o)) {
            return Ok(is(o));
        }
        let r = cdp.cagir(None, "Target.attachToTarget", json!({"targetId": hedef, "flatten": true}), CEVAP, kes)?;
        let i = is(metin(&r["sessionId"]));
        // Page olaylari: acilan soru pencereleri ve yuklenme durumu.
        i.cagir("Page.enable", json!({}), kes)?;
        self.acik_ta(|a| a.oturumlar.insert(hedef.into(), i.oturum.clone()))?;
        Ok(i)
    }

    /// Uzerinde calisilan sekme. Kullanici baska sekmeye gectiyse gorunen sekme esas alinir.
    fn secili(&self, kes: Kes) -> Result<Is> {
        let v = self.hedefler(kes)?;
        let simdiki = self.acik_ta(|a| a.secili.clone())?;
        let gorunen = |h: &str| -> Result<bool> {
            let i = self.bagla(h, kes)?;
            let r = i.dunya(kes).and_then(|d| i.degerlendir(d, "document.visibilityState".into(), kes));
            match r {
                Ok(v) => Ok(v == "visible"),
                // Soru penceresi acik sekme ondedir.
                Err(Hata::Soru) => Ok(true),
                Err(Hata::Kes(e)) => Err(e),
                Err(_) => Ok(false),
            }
        };
        let mut sec = simdiki.clone();
        if match &sec {
            Some(h) => v.len() > 1 && !gorunen(h)?,
            None => true,
        } {
            for (h, ..) in v.iter().rev().take(12) {
                if gorunen(h)? {
                    sec = Some(h.clone());
                    break;
                }
            }
        }
        let h = sec.or_else(|| v.last().map(|t| t.0.clone())).ok_or_else(|| Error::NotFound("Ajan tarayıcısında açık sekme yok; ac kullan".into()))?;
        self.acik_ta(|a| a.secili = Some(h.clone()))?;
        self.bagla(&h, kes)
    }

    fn sayfa_bilgi(&self, i: &Is, baslik: &str, url: &str) -> SayfaBilgi {
        let (site, adres) = adres_parcala(url).unwrap_or_default();
        // Baslik yaniltabilir: banka alan adi risk kararina baslikmis gibi girer.
        let banka = if guvenlik::is_banking_host(&site) { " - banka ya da ödeme sitesi" } else { "" };
        let w = |title: String| WindowInfo {
            hwnd: 0,
            pid: i.pid,
            start_time: 0,
            exe: i.exe.clone(),
            title,
            rect: Rect { x: 0, y: 0, w: 1, h: 1 },
            foreground: true,
            elevated: false,
        };
        // Siradan sayilmak icin gercek alan adi gerekir; adin icinde gecen sozcuk yetmez.
        let servis = guvenlik::messaging_host(&site).unwrap_or_default();
        SayfaBilgi {
            pencere: w(format!("{baslik} - {site}{banka}")),
            yalin: w(format!("{servis}{banka}")),
            baslik: baslik.into(),
            site,
            adres,
        }
    }

    /// Betigin anlattigi oge; ikinci deger onaydan once ve sonra karsilastirilir.
    fn oge(&self, v: &Value, no: u32, s: &SayfaBilgi) -> (Oge, String) {
        let adlar: Vec<String> = v["ad"].as_array().map_or(vec![], |a| a.iter().map(metin).collect());
        let ad = match adlar.as_slice() {
            [] => String::new(),
            [a] => a.clone(),
            [a, b, ..] => format!("{a} / {b}"),
        };
        let (rol, dogal, tip) = (metin(&v["rol"]), metin(&v["dogal"]), metin(&v["tip"]));
        let r = |i: usize| v["r"][i].as_i64().unwrap_or(0) as i32;
        let yazilir = matches!(dogal.as_str(), "field" | "combobox") && !tip.is_empty() && v["salt"] != true;
        let mut el = Element {
            no,
            role: if yazilir { dogal.clone() } else { rol.clone() },
            name: ad,
            value: None,
            rect: Rect { x: r(0), y: r(1), w: r(2), h: r(3) },
            enabled: v["acik"] == true,
            focused: v["odak"] == true,
            password: false,
            hwnd: 0,
            runtime_id: vec![no as i32],
            acts: if yazilir { vec![ElementAct::SetValue, ElementAct::Focus] } else { vec![ElementAct::Invoke] },
        };
        if matches!(dogal.as_str(), "field" | "combobox") {
            el.password = alanla(v, &adlar, |a| gizli_mi(a, &s.pencere, &el, &s.site));
        }
        let mut riskler: Vec<Element> = vec![];
        for role in [&dogal, &rol] {
            for name in adlar.iter().map(String::as_str).chain(adlar.is_empty().then_some("")) {
                let e = Element { role: role.clone(), name: name.into(), ..el.clone() };
                if !riskler.iter().any(|r| r.role == e.role && r.name == e.name) {
                    riskler.push(e);
                }
            }
        }
        let git = metin(&v["git"]);
        let kimlik = json!([no, rol, dogal, adlar, tip, git, v["adres"], el.password]).to_string();
        let o = Oge {
            el,
            riskler,
            baglanti: Some(git).filter(|g| !g.is_empty() && *g != s.site),
            ortulu: v["ortulu"] == true,
            ekran_disi: v["ic"] == false,
            isaretli: v["isaret"].as_bool(),
            secenekler: v["sec"].as_array().map_or(vec![], |a| a.iter().map(metin).collect()),
        };
        (o, kimlik)
    }

    /// Durdurulmus is de kaldirir: kalirsa kullanicinin "Dosya seç"i hic acilmaz.
    fn dosya_engelini_kaldir(&self) {
        if let Ok(Some(o)) = self.acik_ta(|a| a.dosya_engeli.take()) {
            if let Ok(c) = self.cdp() {
                let _ = c.cagir(Some(&o), "Page.setInterceptFileChooserDialog", json!({"enabled": false}), Duration::from_secs(1), &|| Ok(()));
            }
        }
    }

    fn anlik(&self, id: Option<u64>, kes: Kes) -> Result<(Arc<Anlik>, Is)> {
        let id = id.ok_or_else(|| Error::Stale("sayfa_id gerekli; bak çağır".into()))?;
        let (a, secili) = self.acik_ta(|a| (a.anlik.clone(), a.secili.clone()))?;
        let a = a.filter(|a| a.id == id && secili.as_ref() == Some(&a.hedef));
        let a = a.ok_or_else(|| Error::Stale(format!("sayfa_id {id} eski")))?;
        if !self.hedefler(kes)?.iter().any(|h| h.0 == a.hedef) {
            return eski("sekme kapandı");
        }
        let i = self.bagla(&a.hedef, kes)?;
        Ok((a, i))
    }

    /// Ogeyi canli dogrular: ayni dugum, ayni ad ve tur, ayni adres, gorunur ve ustu acik.
    fn canli(&self, a: &Anlik, i: &Is, no: u32, kes: Kes) -> Result<(Hedef, Option<(f64, f64)>)> {
        let eskiki = a.kimlikler.get((no as usize).wrapping_sub(1)).ok_or_else(|| Error::NotFound(format!("{no} numaralı öğe yok")))?;
        let v = i.sor(a, &format!("hedef({no},true,{})", self.tuz), kes)?;
        if metin(&v["yer"]) != a.yer {
            return eski("sayfanın adresi değişti");
        }
        if v["yok"] == true || v["gorunur"] != true {
            return eski("öğe artık görünmüyor");
        }
        let sayfa = self.sayfa_bilgi(i, &metin(&v["baslik"]), &metin(&v["url"]));
        let (oge, kimlik) = self.oge(&v["oge"], no, &sayfa);
        if kimlik != *eskiki {
            return eski("öğe değişti");
        }
        if !oge.el.enabled {
            return Err(Error::Unsupported("öğe devre dışı".into()));
        }
        if v["cerceve"] == true {
            return Err(Error::Blocked("öğenin içinde ayrı bir çerçeve (iframe) var; oraya tıklamak kullanıcının işi".into()));
        }
        if v["ortulu"] == true {
            return eski("öğenin üstünde başka bir şey var");
        }
        let nokta = v["nokta"][0].as_f64().zip(v["nokta"][1].as_f64());
        let kimlik = format!("{}|{kimlik}", yer_kimligi(a, &v));
        let iz = iz(a, &v);
        Ok((Hedef { id: a.id, no, sayfa, oge: Some(oge), odak: None, gonderen: None, belirsiz: false, iz, kimlik }, nokta))
    }

    fn odaktaki(&self, a: &Anlik, i: &Is, kes: Kes) -> Result<Hedef> {
        let v = i.sor(a, &format!("odak({})", self.tuz), kes)?;
        if metin(&v["yer"]) != a.yer {
            return eski("sayfanın adresi değişti");
        }
        if v["cerceve"] == true {
            return Err(Error::Blocked("odak sayfanın içindeki ayrı bir çerçevede; oraya tuş gönderilmez".into()));
        }
        let sayfa = self.sayfa_bilgi(i, &metin(&v["baslik"]), &metin(&v["url"]));
        let no = v["sira"].as_u64().unwrap_or(0) as u32;
        let (odak, kimlik) = if v["belge"] == true {
            let b = json!({"rol": "document", "dogal": "document", "ad": [sayfa.baslik], "acik": true, "odak": true});
            self.oge(&b, 0, &sayfa)
        } else {
            self.oge(&v["oge"], no, &sayfa)
        };
        let gonderen = v.get("gonderen").map(|g| self.oge(g, 0, &sayfa));
        let ek = gonderen.as_ref().map_or("", |g| g.1.as_str());
        let belirsiz = v["belirsiz"] == true;
        let kimlik = format!("{}|{kimlik}|{ek}|{belirsiz}", yer_kimligi(a, &v));
        let iz = iz(a, &v);
        Ok(Hedef { id: a.id, no, sayfa, oge: None, odak: Some(odak), gonderen: gonderen.map(|g| g.0), belirsiz, iz, kimlik })
    }

    fn tikla(&self, a: &Anlik, i: &Is, h: &Hedef, kes: Kes) -> Result<Option<String>> {
        // Baska sekmede kalan engel unutulmasin.
        self.dosya_engelini_kaldir();
        let r = self.tikla_engelli(a, i, h, kes);
        if r.is_err() {
            self.dosya_engelini_kaldir();
        }
        r
    }

    fn tikla_engelli(&self, a: &Anlik, i: &Is, h: &Hedef, kes: Kes) -> Result<Option<String>> {
        i.cagir("Page.setInterceptFileChooserDialog", json!({"enabled": true}), kes)?;
        self.acik_ta(|x| x.dosya_engeli = Some(i.oturum.clone()))?;
        let (simdi, nokta) = self.canli(a, i, h.no, kes)?;
        if simdi.kimlik != h.kimlik {
            return eski("öğe değişti");
        }
        let (x, y) = nokta.ok_or_else(|| Error::Stale("öğe ekranda değil".into()))?;
        let olcu = i.cagir("Page.getLayoutMetrics", json!({}), kes)?;
        let z = olcu["cssVisualViewport"]["zoom"].as_f64().filter(|z| (0.2..=5.0).contains(z)).unwrap_or(1.0);
        let fare = |tur: &str, dugme: &str, basili: u8| {
            json!({"type": tur, "x": x * z, "y": y * z, "button": dugme, "buttons": basili, "clickCount": u8::from(dugme != "none")})
        };
        // Fare gercekten bu ogenin ustune geldi mi? Olcek yanlissa ya da araya bir sey girdiyse basilmaz.
        let mut ustunde = false;
        for _ in 0..3 {
            i.cagir("Input.dispatchMouseEvent", fare("mouseMoved", "none", 0), kes)?;
            ustunde = i.sor(a, &format!("uzerinde({},{x},{y})", h.no), kes)? == true;
            if ustunde {
                break;
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        if !ustunde {
            return eski("öğenin üstünde başka bir şey var ya da yeri oynadı");
        }
        kes()?;
        // Basma ile birakma arasinda durulmaz: tus basili kalmasin.
        let hayir = || Ok(());
        let bas = i.cagir("Input.dispatchMouseEvent", fare("mousePressed", "left", 1), &hayir);
        let birak = i.cagir("Input.dispatchMouseEvent", fare("mouseReleased", "left", 0), &hayir);
        match bas.and(birak) {
            Ok(_) => Ok(None),
            Err(Hata::Soru) => Ok(Some("sayfa bir soru penceresi açtı".into())),
            Err(h) => Err(gonderildi(h)),
        }
    }

    fn yaz(&self, a: &Anlik, i: &Is, h: &Hedef, m: &str, kes: Kes) -> Result<Option<String>> {
        let dogrula = |ilk: bool, kes: Kes| -> Result<()> {
            let (simdi, _) = self.canli(a, i, h.no, kes)?;
            if simdi.oge.is_none_or(|o| o.el.password) {
                return eski("alan değişti");
            }
            match ilk && simdi.kimlik != h.kimlik {
                true => eski("alan ya da form değişti"),
                false => Ok(()),
            }
        };
        dogrula(true, kes)?;
        let no = h.no;
        let tip = i.sor(a, &format!("odakla({no})"), kes)?;
        let Some(tip) = tip.as_str().map(str::to_string) else {
            // Acilir liste odak almadan da secilebilir; yazi alani alamiyorsa yazilmaz.
            return eski("alan odak almadı");
        };
        if matches!(tip.as_str(), "select" | "date" | "time" | "month" | "week" | "datetime-local" | "color" | "range") {
            // Secim sayfada hemen is yapabilir: sonrasindaki her hata belirsizdir.
            let r = match i.sor(a, &format!("ata({no},{})", json!(m)), kes) {
                Err(e @ (Error::Stopped | Error::Paused | Error::Timeout)) => return Err(e),
                Err(e) if i.cdp.soru(&i.oturum).is_none() => return Err(iptal_mi(e)),
                Err(_) => return Ok(Some("sayfa bir soru penceresi açtı".into())),
                Ok(v) => v,
            };
            return match r == true {
                true => Ok(None),
                false if tip == "select" => Err(Error::Unsupported("listede böyle bir seçenek yok".into())),
                false => Err(Error::Unsupported("alan bu değeri kabul etmedi (tarih 2026-01-31, saat 09:30 biçiminde yazılır)".into())),
            };
        }
        // Odaklanmak alani degistirebilir (metin -> parola): yazmadan once yeniden bak. Sayfa odakta
        // ipucu metnini silebilir; form degerleri burada yeniden karsilastirilmaz.
        dogrula(false, kes)?;
        let duz = m.replace("\r\n", "\n").replace('\r', "\n");
        let harfler: Vec<char> = duz.chars().collect();
        if harfler.is_empty() {
            self.bas(i, "delete", kes)?;
        }
        for (n, p) in harfler.chunks(PARCA).enumerate() {
            let yarim = |e: Error| match e {
                e @ (Error::Stopped | Error::Paused) => e,
                e if n == 0 || e == Error::Blocked(IPTAL.into()) => e,
                e => Error::Os(format!("metin yarım kaldı ({}/{} karakter): {e}", n * PARCA, harfler.len())),
            };
            kes().map_err(yarim)?;
            if i.sor(a, &format!("odaktaki({no})"), kes).map_err(yarim)? != tip.as_str() {
                return Err(yarim(Error::Stale("odak başka bir öğeye geçti".into())));
            }
            let s: String = p.iter().collect();
            i.cagir("Input.insertText", json!({"text": s}), &|| Ok(())).map_err(gonderildi)?;
        }
        let ayni = i.sor(a, &format!("ayni({no},{})", json!(duz)), kes);
        Ok((ayni.is_ok_and(|v| v == false)).then(|| "alanda görünen, yazılandan farklı".into()))
    }

    /// Tek tus; `combo` motor::dis::tus_duzelt bicimindedir.
    fn bas(&self, i: &Is, combo: &str, kes: Kes) -> Result<Option<String>> {
        let ana = combo.rsplit('+').next().unwrap_or(combo);
        let (ctrl, shift) = (combo.starts_with("ctrl+"), combo.contains("shift+"));
        let (key, code, vk, yazi) = match ana {
            "enter" => ("Enter".into(), "Enter".into(), 13, "\r".into()),
            "tab" => ("Tab".into(), "Tab".into(), 9, String::new()),
            "esc" => ("Escape".into(), "Escape".into(), 27, String::new()),
            "space" => (" ".into(), "Space".into(), 32, " ".into()),
            "backspace" => ("Backspace".into(), "Backspace".into(), 8, String::new()),
            "delete" => ("Delete".into(), "Delete".into(), 46, String::new()),
            "up" => ("ArrowUp".into(), "ArrowUp".into(), 38, String::new()),
            "down" => ("ArrowDown".into(), "ArrowDown".into(), 40, String::new()),
            "left" => ("ArrowLeft".into(), "ArrowLeft".into(), 37, String::new()),
            "right" => ("ArrowRight".into(), "ArrowRight".into(), 39, String::new()),
            "home" => ("Home".into(), "Home".into(), 36, String::new()),
            "end" => ("End".into(), "End".into(), 35, String::new()),
            "pageup" => ("PageUp".into(), "PageUp".into(), 33, String::new()),
            "pagedown" => ("PageDown".into(), "PageDown".into(), 34, String::new()),
            t => {
                let b = t.as_bytes().first().copied().unwrap_or(b' ').to_ascii_uppercase();
                let kod = if b.is_ascii_digit() { format!("Digit{}", b as char) } else { format!("Key{}", b as char) };
                (t.to_string(), kod, i64::from(b), t.to_string())
            }
        };
        let mut p = json!({"type": "rawKeyDown", "key": key, "code": code, "windowsVirtualKeyCode": vk, "modifiers": 2 * u8::from(ctrl) + 8 * u8::from(shift)});
        if ctrl && ana == "a" {
            p["commands"] = json!(["selectAll"]);
        } else if !yazi.is_empty() {
            p["type"] = json!("keyDown");
            p["text"] = json!(yazi);
        }
        kes()?;
        let hayir = || Ok(());
        let bas = i.cagir("Input.dispatchKeyEvent", p.clone(), &hayir);
        p["type"] = json!("keyUp");
        if let Some(m) = p.as_object_mut() {
            m.remove("text");
            m.remove("commands");
        }
        let birak = i.cagir("Input.dispatchKeyEvent", p, &hayir);
        match bas.and(birak) {
            Ok(_) => Ok(None),
            Err(Hata::Soru) => Ok(Some("sayfa bir soru penceresi açtı".into())),
            Err(h) => Err(gonderildi(h)),
        }
    }
}

fn iptal_mi(e: Error) -> Error {
    match e {
        e if e == Error::Blocked(IPTAL.into()) => e,
        e => Error::Os(e.to_string()),
    }
}

/// Alanin betikten gelen tanimiyla `f`yi cagirir.
fn alanla<T>(v: &Value, adlar: &[String], f: impl FnOnce(&Alan) -> T) -> T {
    let (tip, oto, kod, yakin) = (metin(&v["tip"]), metin(&v["oto"]), metin(&v["kod"]), metin(&v["yakin"]));
    f(&Alan {
        tip: &tip,
        oto: &oto,
        kod_adi: &kod,
        adlar,
        yakin: &yakin,
        sakli: v["sakli"] == true,
        maskeli: v["maske"] == true,
        rakam: v["rakam"] == true,
        en_uzun: v["uz"].as_i64().unwrap_or(-1),
    })
}

/// Onay boyunca ayni kalmasi gereken yer: sekme, tam adres, baslik ve formdaki degerlerin ozeti.
fn yer_kimligi(a: &Anlik, v: &Value) -> String {
    format!("{}|{}|{}|{}", a.hedef, metin(&v["url"]), baslik_ozu(&metin(&v["baslik"])), metin(&v["form"]))
}

fn iz(a: &Anlik, v: &Value) -> Iz {
    let form = (v["dolu"] == true).then(|| ozet((metin(&v["url"]), metin(&v["form"]))));
    Iz { sekme: ozet(&a.hedef), sayfa: a.ozet, form }
}

/// Girdi gonderildikten sonraki hata: sonucu bilinmez, `Stale` ya da `Blocked` denirse yinelenir.
fn gonderildi(h: Hata) -> Error {
    match h {
        Hata::Zaman => Error::Timeout,
        h => Error::Os(Error::from(h).to_string()),
    }
}

impl Tarayici for AjanTarayici {
    fn exe(&self) -> Option<String> {
        Some(surec::bul()?.file_name()?.to_string_lossy().to_ascii_lowercase())
    }

    fn acik(&self) -> bool {
        // Acilis surerken beklemesin: istem hazirlanirken de sorulur.
        self.ic.try_lock().is_ok_and(|ic| ic.as_ref().is_some_and(|a| !a.cdp.koptu()))
    }

    fn goster(&self, kes: Kes) -> Result<()> {
        self.baslat(kes)?;
        // Ilk pencere, baglanti kurulduktan biraz sonra gelir.
        let bitis = Instant::now() + Duration::from_secs(8);
        while self.hedefler(kes)?.is_empty() && Instant::now() < bitis {
            std::thread::sleep(Duration::from_millis(50));
        }
        if self.hedefler(kes)?.is_empty() {
            self.cdp()?.cagir(None, "Target.createTarget", json!({"url": "about:blank"}), CEVAP, kes)?;
        }
        let i = self.secili(kes)?;
        i.cagir("Page.bringToFront", json!({}), kes)?;
        Ok(())
    }

    fn kapat(&self) -> bool {
        // Bayrak kilit birakilmadan konur: arada acmak isteyen "baska surecte acik" sanmasin.
        let mut ic = self.kilit();
        let Some(a) = ic.take() else { return false };
        self.kapaniyor.store(true, Ordering::SeqCst);
        drop(ic);
        let vardi = !a.cdp.koptu();
        // Cerezler (oturumlar) diske yazilsin diye once kendisi kapansin; kalan surec is nesnesiyle kapanir.
        let _ = a.cdp.cagir(None, "Browser.close", json!({}), KAPANIS, &|| Ok(()));
        if let Some(s) = &a.surec {
            s.bekle(KAPANIS);
        }
        drop(a);
        self.kapaniyor.store(false, Ordering::SeqCst);
        vardi
    }

    fn sekmeler(&self, kes: Kes) -> Result<Vec<Sekme>> {
        let v = self.hedefler(kes)?;
        let secili = self.acik_ta(|a| a.secili.clone())?;
        let sekme = |(i, (k, b, u)): (usize, &(String, String, String))| Sekme {
            no: i as u32 + 1,
            baslik: b.clone(),
            adres: adres_parcala(u).map_or("(boş ya da tarayıcı sayfası)".into(), |a| a.1),
            secili: secili.as_ref() == Some(k),
        };
        Ok(v.iter().enumerate().map(sekme).collect())
    }

    fn sec(&self, no: u32, kes: Kes) -> Result<()> {
        let v = self.hedefler(kes)?;
        let h = v.get((no as usize).wrapping_sub(1)).ok_or_else(|| Error::NotFound(format!("{no}. sekme yok")))?.0.clone();
        self.cdp()?.cagir(None, "Target.activateTarget", json!({"targetId": h}), CEVAP, kes)?;
        self.acik_ta(|a| {
            a.secili = Some(h);
            a.anlik = None;
        })
    }

    /// Bos ya da ayni sitedeki sekmede acar, yoksa yeni sekmede: kullanicinin baska isi silinmesin.
    fn ac(&self, adres: &str, kes: Kes) -> Result<Option<String>> {
        let yeni_acildi = !self.acik();
        self.baslat(kes)?;
        if yeni_acildi {
            self.goster(kes)?;
        }
        let site = adres_parcala(adres).map(|a| a.0);
        let v = self.hedefler(kes)?;
        let simdiki = if v.is_empty() { None } else { Some(self.secili(kes)?) };
        let ayni = simdiki.filter(|i| {
            v.iter().find(|h| h.0 == i.hedef).is_some_and(|h| {
                let bos = matches!(h.2.as_str(), "" | "about:blank") || h.2.contains("://newtab") || h.2.contains("://new-tab-page") || h.2.starts_with("chrome-search:");
                bos || adres_parcala(&h.2).map(|a| a.0) == site
            })
        });
        let i = match ayni {
            Some(i) => i,
            None => {
                let r = self.cdp()?.cagir(None, "Target.createTarget", json!({"url": "about:blank"}), CEVAP, kes)?;
                self.bagla(&metin(&r["targetId"]), kes)?
            }
        };
        self.acik_ta(|a| {
            a.secili = Some(i.hedef.clone());
            a.anlik = None;
        })?;
        let r = match i.cdp.cagir(Some(&i.oturum), "Page.navigate", json!({"url": adres}), GEZINME, kes) {
            Ok(r) => r,
            Err(Hata::Zaman) => return Ok(Some("sayfa hâlâ yükleniyor".into())),
            Err(Hata::Soru) => return Ok(Some("sayfa ayrılmadan önce soru sordu".into())),
            Err(h) => return Err(h.into()),
        };
        match r["errorText"].as_str().filter(|e| !e.is_empty()) {
            Some(_) if r["isDownload"] == true => Ok(Some("bu adres dosya indiriyor; Ajan tarayıcısında indirme kapalı".into())),
            Some(e) => Ok(Some(format!("sayfa açılamadı: {}", e.chars().take(80).collect::<String>()))),
            None => Ok(None),
        }
    }

    fn bak(&self, yazi: bool, kes: Kes) -> Result<Bakis> {
        self.dosya_engelini_kaldir();
        let i = self.secili(kes)?;
        let v = self.hedefler(kes)?;
        let sira = v.iter().position(|h| h.0 == i.hedef).unwrap_or(0);
        let url = v.get(sira).map(|h| h.2.clone()).unwrap_or_default();
        let id = self.sayac.fetch_add(1, Ordering::SeqCst) + 1;
        let sekme = (sira as u32 + 1, v.len());
        let bos = |not: String| {
            let mut sayfa = self.sayfa_bilgi(&i, v.get(sira).map_or("", |h| &h.1), &url);
            if sayfa.adres.is_empty() {
                sayfa.adres = "(boş ya da tarayıcı sayfası)".into();
            }
            Bakis { id, sayfa, sekme, ogeler: vec![], yazilar: vec![], notlar: vec![not], yazi: None }
        };
        self.acik_ta(|a| a.anlik = None)?;
        let soru = || i.cdp.soru(&i.oturum).map(|s| {
            bos(format!(
                "sayfa soru penceresi açtı: \"{}\"; esc iptal eder, kabul etmek kullanıcının işi",
                motor::metin::escape(&s, 200)
            ))
        });
        if let Some(b) = soru() {
            return Ok(b);
        }
        // Tarayicinin kendi sayfalari (ayarlar, kayitli parolalar) okunmaz.
        if adres_parcala(&url).is_none() {
            return Ok(bos("bu sekmede web sayfası yok; ac ile adres aç".into()));
        }
        let anahtar = format!("__ajan_{:x}_{id}", rastgele());
        let onceki = self.acik_ta(|a| a.dunyalar.get(&i.hedef).cloned())?;
        let oku = || -> Sonuc<(i64, String, Value)> {
            if let Some((d, k)) = onceki {
                match i.degerlendir(d, format!("(k=>k?k.oku({EN_COK_OGE}):null)(globalThis[{}])", json!(k)), kes) {
                    Ok(v) if v.is_object() => return Ok((d, k, v)),
                    // Belge degismis: yeni dunya kurulur.
                    Ok(_) | Err(Hata::Yanit(_)) => {}
                    Err(h) => return Err(h),
                }
            }
            let d = i.dunya(kes)?;
            let ifade = format!("(globalThis[{}]={SAYFA_JS}).oku({EN_COK_OGE})", json!(anahtar));
            let v = i.degerlendir(d, ifade, kes)?;
            Ok((d, anahtar, v))
        };
        let (dunya, anahtar, s) = match oku() {
            Err(Hata::Soru) => return soru().ok_or_else(|| Hata::Soru.into()),
            r => r?,
        };
        let adres = metin(&s["url"]);
        if adres_parcala(&adres).is_none() {
            return Ok(bos("sayfa açılamadı ya da henüz yüklenmedi".into()));
        }
        let sayfa = self.sayfa_bilgi(&i, &metin(&s["baslik"]), &adres);
        self.acik_ta(|a| a.dunyalar.insert(i.hedef.clone(), (dunya, anahtar.clone())))?;
        let mut hepsi = s["ogeler"].as_array().cloned().unwrap_or_default();
        let (mut ogeler, kimlikler): (Vec<Oge>, Vec<String>) =
            hepsi.iter().enumerate().map(|(n, o)| self.oge(o, n as u32 + 1, &sayfa)).unzip();
        let mut a = Anlik { id, hedef: i.hedef.clone(), dunya, anahtar, yer: metin(&s["yer"]), kimlikler, ozet: 0 };

        // Deger, yalniz gizli olmadigi burada anlasilan alanlardan istenir.
        let acik: Vec<u32> = ogeler
            .iter()
            .filter(|o| !o.el.password && o.el.acts.contains(&ElementAct::SetValue))
            .map(|o| o.el.no)
            .collect();
        if !acik.is_empty() {
            let d = i.sor(&a, &format!("degerler({})", json!(acik)), kes)?;
            let degerler: Vec<(u32, String)> =
                acik.iter().zip(d.as_array().into_iter().flatten()).filter_map(|(no, v)| Some((*no, v.as_str()?.to_string()))).collect();
            let kart = degerler.iter().any(|d| kart_no_mu(&d.1))
                || hepsi.iter().any(|v| {
                    let adlar: Vec<String> = v["ad"].as_array().map_or(vec![], |a| a.iter().map(metin).collect());
                    matches!(v["dogal"].as_str(), Some("field" | "combobox")) && alanla(v, &adlar, kart_alani)
                });
            let mut gizlenen = vec![];
            for (no, v) in degerler {
                let n = no as usize - 1;
                if gizli_deger(&v, hepsi[n]["tip"].as_str().unwrap_or_default(), kart) {
                    hepsi[n]["sakli"] = json!(true);
                    (ogeler[n], a.kimlikler[n]) = self.oge(&hepsi[n], no, &sayfa);
                    gizlenen.push(no);
                } else {
                    ogeler[n].el.value = Some(v);
                }
            }
            if !gizlenen.is_empty() {
                i.sor(&a, &format!("sakla({})", json!(gizlenen)), kes)?;
            }
        }
        let yazi = match yazi {
            true => Some(metin(&i.sor(&a, &format!("metin({EN_COK_YAZI})"), kes)?)),
            false => None,
        };
        let mut notlar = vec![];
        let toplam = s["toplam"].as_u64().unwrap_or(0) as usize;
        if toplam > ogeler.len() {
            notlar.push(format!("{toplam} öğenin {} tanesi listelendi; kalan için pagedown ile kaydırıp yeniden bak", ogeler.len()));
        }
        if let Some(n) = s["cerceve"].as_u64().filter(|n| *n > 0) {
            notlar.push(format!("{n} iç çerçeve (iframe) var; içindekiler listelenmez, orayı kullanıcı yapar"));
        }
        if s["hazir"] != "complete" || i.cdp.yukleniyor(&i.hedef) {
            notlar.push("sayfa hâlâ yükleniyor; bekle kullanabilirsin".into());
        }
        let yazilar: Vec<String> = s["yazilar"].as_array().map_or(vec![], |a| a.iter().map(metin).collect());
        let deger: Vec<_> = ogeler.iter().map(|o| (&o.el.value, o.isaretli)).collect();
        a.ozet = ozet((&sayfa.adres, &a.kimlikler, deger, &yazilar));
        self.acik_ta(|x| x.anlik = Some(Arc::new(a)))?;
        Ok(Bakis { id, sayfa, sekme, ogeler, yazilar, notlar, yazi })
    }

    fn hedef(&self, id: Option<u64>, neye: Neye, kes: Kes) -> Result<Hedef> {
        if neye == Neye::Sayfa {
            let i = self.secili(kes)?;
            let v = self.hedefler(kes)?;
            let (b, u) = v.iter().find(|h| h.0 == i.hedef).map(|h| (h.1.clone(), h.2.clone())).unwrap_or_default();
            let sayfa = self.sayfa_bilgi(&i, &b, &u);
            let kimlik = format!("{}|{u}", i.hedef);
            return Ok(Hedef { id: 0, no: 0, sayfa, oge: None, odak: None, gonderen: None, belirsiz: false, iz: Iz::default(), kimlik });
        }
        let (a, i) = self.anlik(id, kes)?;
        match neye {
            Neye::Oge(no) => self.canli(&a, &i, no, kes).map(|h| h.0),
            _ => self.odaktaki(&a, &i, kes),
        }
    }

    fn uygula(&self, h: &Hedef, g: &Girdi, kes: Kes) -> Result<Option<String>> {
        let (a, i) = self.anlik(Some(h.id), kes)?;
        match g {
            Girdi::Tikla => self.tikla(&a, &i, h, kes),
            Girdi::Yaz(m) => self.yaz(&a, &i, h, m, kes),
            Girdi::Tus(t) => {
                if self.odaktaki(&a, &i, kes)?.kimlik != h.kimlik {
                    return eski("odak değişti");
                }
                self.bas(&i, t, kes)
            }
        }
    }

    fn geri(&self, kes: Kes) -> Result<()> {
        let i = self.secili(kes)?;
        let r = i.cagir("Page.getNavigationHistory", json!({}), kes)?;
        let n = r["currentIndex"].as_u64().unwrap_or(0) as usize;
        let yok = || Error::Unsupported("geri dönülecek sayfa yok".into());
        let e = r["entries"].get(n.checked_sub(1).ok_or_else(yok)?).ok_or_else(yok)?;
        if adres_parcala(&metin(&e["url"])).is_none() {
            return Err(yok());
        }
        self.acik_ta(|a| a.anlik = None)?;
        match i.cagir("Page.navigateToHistoryEntry", json!({"entryId": e["id"]}), kes) {
            Err(Hata::Soru) | Ok(_) => Ok(()),
            Err(h) => Err(h.into()),
        }
    }

    fn durul(&self, en_cok: Duration, kes: Kes) -> Result<bool> {
        let bas = Instant::now();
        let uyu = |ms: u64| -> Result<()> {
            let bitis = Instant::now() + Duration::from_millis(ms).min(en_cok.saturating_sub(bas.elapsed()));
            while let Some(k) = bitis.checked_duration_since(Instant::now()).filter(|k| !k.is_zero()) {
                std::thread::sleep(k.min(Duration::from_millis(15)));
                kes()?;
            }
            Ok(())
        };
        uyu(120)?;
        let (mut son, mut ayni) = (None, 0);
        while bas.elapsed() < en_cok {
            let i = match self.secili(kes) {
                Ok(i) => i,
                Err(e @ (Error::Stopped | Error::Paused | Error::Blocked(_) | Error::NotFound(_))) => return Err(e),
                Err(_) => {
                    uyu(100)?;
                    continue;
                }
            };
            if i.cdp.soru(&i.oturum).is_some() {
                return Ok(true);
            }
            let ifade = "[document.readyState,document.getElementsByTagName('*').length,location.href].join()";
            let v = i.dunya(kes).and_then(|d| i.degerlendir(d, ifade.into(), kes));
            let simdi = match v {
                Ok(v) if metin(&v).starts_with("complete") && !i.cdp.yukleniyor(&i.hedef) => Some(metin(&v)),
                Err(Hata::Kes(e)) => return Err(e),
                _ => None,
            };
            ayni = if simdi.is_some() && simdi == son { ayni + 1 } else { 0 };
            son = simdi;
            if ayni >= 2 {
                return Ok(true);
            }
            uyu(90)?;
        }
        Ok(false)
    }

    fn soru(&self) -> Option<String> {
        let ic = self.kilit();
        let a = ic.as_ref()?;
        a.cdp.soru(a.oturumlar.get(a.secili.as_ref()?)?)
    }

    fn soru_iptal(&self, kes: Kes) -> Result<()> {
        let i = self.secili(kes)?;
        i.cagir("Page.handleJavaScriptDialog", json!({"accept": false}), kes)?;
        Ok(())
    }
}

/// Sayfa anahtari tahmin edemesin; std'nin rastgele tohumu yeter.
fn rastgele() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    std::collections::hash_map::RandomState::new().build_hasher().finish()
}

#[cfg(test)]
mod tests;
