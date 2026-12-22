//! Once sahte borularla (tarayici yok), sonra `#[ignore]` ile gercek, gorunmez tarayici ve yerel sayfalarla.
use super::*;
use motor::{Cancel, Config, Engine, Parts};
use serde_json::Map;
use std::io::{Read, Write};
use std::sync::mpsc::{channel, Receiver, Sender};

// ---- sahte masaustu: hicbir girdi gonderilmez ----

struct Bos;
fn yok<T>() -> Result<T> {
    Err(Error::Unsupported("sahte".into()))
}
impl Screen for Bos {
    fn capture(&self, _: &Target, _: u32) -> Result<Frame> {
        yok()
    }
    fn monitors(&self) -> Result<Vec<Rect>> {
        yok()
    }
}
impl Input for Bos {
    fn click(&self, _: &StopToken, _: i32, _: i32, _: Button, _: u8) -> Result<()> {
        panic!("gercek fareye gidildi")
    }
    fn type_text(&self, _: &StopToken, _: &str) -> Result<()> {
        panic!("gercek klavyeye gidildi")
    }
    fn key(&self, _: &StopToken, _: &str) -> Result<()> {
        panic!("gercek klavyeye gidildi")
    }
    fn scroll(&self, _: &StopToken, _: i32, _: i32, _: Option<(i32, i32)>) -> Result<()> {
        yok()
    }
    fn drag(&self, _: &StopToken, _: (i32, i32), _: (i32, i32)) -> Result<()> {
        yok()
    }
    fn release_all(&self) {}
}
impl Elements for Bos {
    fn list(&self, _: &WindowInfo, _: usize, _: Duration) -> Result<Vec<Element>> {
        yok()
    }
    fn refind(&self, _: &Element) -> Result<Element> {
        yok()
    }
    fn at_point(&self, _: i32, _: i32) -> Result<Option<Element>> {
        yok()
    }
    fn focused(&self) -> Result<Option<Element>> {
        yok()
    }
    fn act(&self, _: &StopToken, _: &Element, _: ElementAct, _: Option<&str>) -> Result<()> {
        yok()
    }
}
impl Desktop for Bos {
    fn windows(&self) -> Result<Vec<WindowInfo>> {
        yok()
    }
    fn foreground(&self) -> Result<Option<WindowInfo>> {
        yok()
    }
    fn refresh(&self, _: &WindowInfo) -> Result<WindowInfo> {
        yok()
    }
    fn focus(&self, _: &WindowInfo) -> Result<()> {
        yok()
    }
    fn open_app(&self, _: &str) -> Result<()> {
        yok()
    }
    fn open_url(&self, _: &str) -> Result<()> {
        panic!("gunluk tarayici acildi")
    }
}

type Cevapla = Box<dyn FnMut(&ConfirmRequest) -> bool + Send>;
#[derive(Clone)]
struct Onayci {
    sorulan: Arc<Mutex<Vec<ConfirmRequest>>>,
    cevap: Arc<Mutex<Cevapla>>,
}
impl Confirm for Onayci {
    fn ask(&self, r: &ConfirmRequest, _: &StopToken, _: Duration) -> bool {
        self.sorulan.lock().unwrap().push(r.clone());
        (self.cevap.lock().unwrap())(r)
    }
}

struct Kit {
    e: Arc<Engine>,
    t: Arc<AjanTarayici>,
    stop: StopToken,
    onay: Onayci,
}
impl Kit {
    fn yeni(t: AjanTarayici, mode: Mode) -> Kit {
        let onay = Onayci { sorulan: Arc::default(), cevap: Arc::new(Mutex::new(Box::new(|_| false))) };
        let (b, stop, t) = (Arc::new(Bos), StopToken::new(), Arc::new(t));
        let parts = Parts {
            screen: b.clone(),
            input: b.clone(),
            elements: b.clone(),
            desktop: b,
            confirm: Arc::new(onay.clone()),
            risk: Arc::new(|a: &Action, c: &RiskContext| guvenlik::assess(a, c)),
            stop: stop.clone(),
            active: Arc::new(|_| {}),
        };
        let cfg = Config { mode, only_app: None, max_edge: 1000, confirm_timeout: Duration::from_secs(5), log_path: None };
        let e = Engine::new(parts, cfg).with_siradan(Arc::new(guvenlik::siradan)).with_tarayici(t.clone());
        Kit { e: Arc::new(e), t, stop, onay }
    }
    fn cevap(&self, f: impl FnMut(&ConfirmRequest) -> bool + Send + 'static) {
        *self.onay.cevap.lock().unwrap() = Box::new(f);
    }
    fn sorulan(&self) -> usize {
        self.onay.sorulan.lock().unwrap().len()
    }
    /// (metin, hata mi)
    fn arac(&self, v: Value) -> (String, bool) {
        arac(&self.e, v, &Cancel::default())
    }
}
fn arac(e: &Engine, v: Value, c: &Cancel) -> (String, bool) {
    let a: Map<String, Value> = v.as_object().unwrap().clone();
    let r = motor::mcp::call_direct(e, "tarayici", a, c);
    let m = r["content"][0]["text"].as_str().unwrap().to_string();
    println!("--- {v}\n{m}");
    (m, r["isError"] == true)
}
fn sayfa_id(m: &str) -> u64 {
    // Hata satirinda eski kimlik gecebilir; bakisin kendi satiri esas.
    let l = m.lines().find_map(|l| l.strip_prefix("sayfa_id ")).unwrap_or_else(|| panic!("sayfa_id yok: {m}"));
    l.split(' ').next().unwrap().parse().unwrap()
}
/// Adi `ad` olan ogenin numarasi.
fn no(m: &str, ad: &str) -> u32 {
    m.lines()
        .find(|l| l.contains(&format!("\"{ad}")) && l.starts_with(|c: char| c.is_ascii_digit()))
        .unwrap_or_else(|| panic!("{ad} yok: {m}"))
        .split(' ')
        .next()
        .unwrap()
        .parse()
        .unwrap()
}

// ---- sahte CDP ----

struct Giris(Receiver<Vec<u8>>, Vec<u8>);
impl Read for Giris {
    fn read(&mut self, o: &mut [u8]) -> std::io::Result<usize> {
        if self.1.is_empty() {
            let Ok(v) = self.0.recv() else { return Ok(0) };
            self.1 = v;
        }
        let n = o.len().min(self.1.len());
        o[..n].copy_from_slice(&self.1[..n]);
        self.1.drain(..n);
        Ok(n)
    }
}
type Isle = Box<dyn FnMut(&Value, &Sender<Vec<u8>>) + Send>;
struct Cikis(Vec<u8>, Isle, Option<Sender<Vec<u8>>>);
impl Write for Cikis {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.extend_from_slice(b);
        while let Some(i) = self.0.iter().position(|c| *c == 0) {
            let l: Vec<u8> = self.0.drain(..=i).collect();
            let v: Value = serde_json::from_slice(&l[..i]).unwrap();
            if v["method"] == "Test.kop" {
                self.2 = None;
            } else if let Some(tx) = &self.2 {
                (self.1)(&v, tx);
            }
        }
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
fn yolla(tx: &Sender<Vec<u8>>, v: Value) {
    let mut b = v.to_string().into_bytes();
    b.push(0);
    // Boru iletiyi istedigi yerden bolebilir.
    let orta = b.len() / 2;
    let son = b.split_off(orta);
    let _ = tx.send(b);
    let _ = tx.send(son);
}
fn sahte(f: impl FnMut(&Value, &Sender<Vec<u8>>) + Send + 'static) -> Cdp {
    let (tx, rx) = channel();
    Cdp::yeni(Giris(rx, vec![]), Cikis(vec![], Box::new(f), Some(tx))).unwrap()
}
const HAYIR: Kes = &|| Ok(());

#[test]
fn cevap_bolunse_de_eslesir_hata_ve_kopma_ayrilir() {
    let c = sahte(|v, tx| match v["method"].as_str().unwrap() {
        "A" => {
            yolla(tx, json!({"method": "Baska.olay", "params": {}}));
            yolla(tx, json!({"id": v["id"], "result": {"x": v["params"]["x"]}}));
        }
        "B" => yolla(tx, json!({"id": v["id"], "error": {"message": "olmadi"}})),
        _ => {}
    });
    let s = Duration::from_secs(2);
    assert_eq!(c.cagir(None, "A", json!({"x": "ğ\u{0}"}), s, HAYIR), Ok(json!({"x": "ğ\u{0}"})));
    assert_eq!(c.cagir(None, "B", json!({}), s, HAYIR), Err(Hata::Yanit("olmadi".into())));
    assert_eq!(c.cagir(None, "C", json!({}), Duration::from_millis(60), HAYIR), Err(Hata::Zaman));
    assert_eq!(c.cagir(None, "Test.kop", json!({}), s, HAYIR), Err(Hata::Koptu));
    assert!(c.koptu());
    assert_eq!(c.cagir(None, "A", json!({}), s, HAYIR), Err(Hata::Koptu));
}

#[test]
fn beklerken_durdurma_hemen_keser() {
    let c = sahte(|_, _| {});
    let stop = StopToken::new();
    let s2 = stop.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(80));
        s2.stop();
    });
    let bas = Instant::now();
    let r = c.cagir(None, "X", json!({}), Duration::from_secs(10), &|| stop.check());
    assert_eq!(r, Err(Hata::Kes(Error::Stopped)));
    assert!(bas.elapsed() < Duration::from_millis(500), "{:?}", bas.elapsed());
}

#[test]
fn acik_soru_penceresi_beklemeyi_birakir_yalniz_iptal_gecer() {
    let c = sahte(|v, tx| match v["method"].as_str().unwrap() {
        "Tikla" => yolla(tx, json!({"method": "Page.javascriptDialogOpening", "sessionId": "s", "params": {"message": "Silinsin mi?"}})),
        "Page.handleJavaScriptDialog" => {
            assert_eq!(v["params"]["accept"], false);
            yolla(tx, json!({"method": "Page.javascriptDialogClosed", "sessionId": "s", "params": {}}));
            yolla(tx, json!({"id": v["id"], "result": {}}));
        }
        _ => yolla(tx, json!({"id": v["id"], "result": {}})),
    });
    let s = Duration::from_secs(3);
    assert_eq!(c.cagir(Some("s"), "Tikla", json!({}), s, HAYIR), Err(Hata::Soru));
    assert_eq!(c.soru("s").as_deref(), Some("Silinsin mi?"));
    assert_eq!(c.cagir(Some("s"), "Runtime.evaluate", json!({}), s, HAYIR), Err(Hata::Soru));
    assert!(c.cagir(Some("baska"), "Runtime.evaluate", json!({}), s, HAYIR).is_ok());
    assert!(c.cagir(Some("s"), "Page.handleJavaScriptDialog", json!({"accept": false}), s, HAYIR).is_ok());
    assert!(c.cagir(Some("s"), "Runtime.evaluate", json!({}), s, HAYIR).is_ok());
}

#[test]
fn adres_alan_adi_ve_sorgusuz_yola_ayrilir() {
    let b = |s: &str| adres_parcala(s).map(|(a, b)| format!("{a} {b}"));
    assert_eq!(b("https://Ornek.com:8443/a/b?token=gizli#x").as_deref(), Some("ornek.com https://Ornek.com:8443/a/b"));
    assert_eq!(b("http://[::1]:80/x").as_deref(), Some("::1 http://[::1]:80/x"));
    assert_eq!(b("https://banka.com@kotu.com/x").as_deref(), Some("kotu.com https://kotu.com/x"));
    for u in ["about:blank", "chrome://settings", "edge://newtab/", "file:///c:/x", "data:text/html,a", ""] {
        assert_eq!(b(u), None, "{u}");
    }
}

/// Tek sekmeli, tek ogeli sahte tarayici: `oge` betigin anlattigi ogedir.
fn sahte_sayfa(url: &str, baslik: &str, oge: Value, gonderilen: Arc<Mutex<Vec<String>>>) -> AjanTarayici {
    let (url, baslik) = (url.to_string(), baslik.to_string());
    let cdp = sahte(move |v, tx| {
        let y = v["method"].as_str().unwrap();
        let ifade = v["params"]["expression"].as_str().unwrap_or_default();
        let s = json!({"url": url, "yer": url, "baslik": baslik, "hazir": "complete"});
        let ile = |k: Value| {
            let mut s = s.clone();
            s.as_object_mut().unwrap().extend(k.as_object().unwrap().clone());
            s
        };
        let deger = |v: Value| json!({"result": {"value": v}});
        let r = match y {
            "Target.getTargets" => json!({"targetInfos": [{"targetId": "T", "type": "page", "title": baslik, "url": url}]}),
            "Target.attachToTarget" => json!({"sessionId": "S"}),
            "Page.createIsolatedWorld" => json!({"executionContextId": 7}),
            "Runtime.evaluate" if ifade.contains(".oku(") => {
                deger(ile(json!({"ogeler": [oge], "yazilar": [], "cerceve": 0, "toplam": 1})))
            }
            "Runtime.evaluate" if ifade.contains("k.hedef(") => deger(json!({"v": ile(json!({"oge": oge, "gorunur": true, "ortulu": false, "nokta": [5.0, 5.0]}))})),
            "Runtime.evaluate" if ifade.contains("k.odak(") => deger(json!({"v": ile(json!({"oge": oge, "sira": 1}))})),
            "Runtime.evaluate" if ifade.contains("k.uzerinde") => deger(json!({"v": true})),
            "Runtime.evaluate" if ifade.contains("k.odakla(") || ifade.contains("k.odaktaki(") => deger(json!({"v": oge["tip"]})),
            "Runtime.evaluate" if ifade.contains("k.degerler") => {
                gonderilen.lock().unwrap().push("deger".into());
                deger(json!({"v": ["Eski"]}))
            }
            "Runtime.evaluate" if ifade.contains("k.ata(") && baslik != "Bozuk" => deger(json!({"v": true})),
            "Runtime.evaluate" if ifade.contains("readyState") => deger(json!("complete,1,x")),
            "Runtime.evaluate" if ifade.contains("visibility") => deger(json!("visible")),
            "Runtime.evaluate" if !ifade.contains("k.ata(") => deger(json!({"v": true})),
            // "Bozuk" sayfada gonderilen girdinin sonucu bilinmez.
            y if baslik == "Bozuk" && (y == "Input.dispatchMouseEvent" && v["params"]["type"] == "mousePressed" || ifade.contains("k.ata(")) => {
                return yolla(tx, json!({"id": v["id"], "error": {"message": "Cannot find context with specified id"}}));
            }
            y if y.starts_with("Input.") => {
                gonderilen.lock().unwrap().push(format!("{} {}", v["params"]["type"].as_str().unwrap_or("yazi"), v["params"]["text"].as_str().unwrap_or("")));
                json!({})
            }
            _ => json!({}),
        };
        yolla(tx, json!({"id": v["id"], "result": r}));
    });
    let t = AjanTarayici::yeni(PathBuf::new(), String::new(), true);
    let a = AjanTarayici::kur(cdp, None, "msedge.exe".into(), 1, None, HAYIR).unwrap();
    *t.kilit() = Some(a);
    t
}
fn dugme(ad: &str) -> Value {
    json!({"rol": "button", "dogal": "button", "ad": [ad], "tip": "", "acik": true, "ic": true, "r": [0, 0, 50, 20]})
}
fn alan(ad: &str, tip: &str, kod: &str) -> Value {
    json!({"rol": "field", "dogal": "field", "ad": [ad], "tip": tip, "kod": kod, "acik": true, "ic": true, "uz": -1, "r": [0, 0, 50, 20]})
}
fn sahte_kit(url: &str, baslik: &str, oge: Value, mode: Mode) -> (Kit, Arc<Mutex<Vec<String>>>) {
    let g = Arc::<Mutex<Vec<String>>>::default();
    (Kit::yeni(sahte_sayfa(url, baslik, oge, g.clone()), mode), g)
}
/// Edge/Chrome kurulu olmayan makinede arac bastan "bulunamadi" der.
fn tarayici_var() -> bool {
    surec::bul().is_some()
}

#[test]
fn zararsiz_dugmeye_basilir_riskli_dugme_onaysiz_basilmaz() {
    if !tarayici_var() {
        return;
    }
    let (k, g) = sahte_kit("https://ornek.com/", "Örnek", dugme("Devamını oku"), Mode::Drive);
    let id = sayfa_id(&k.arac(json!({"islem": "bak"})).0);
    let (m, hata) = k.arac(json!({"islem": "tikla", "sayfa_id": id, "no": 1}));
    assert!(!hata && m.starts_with("tamam") && k.sorulan() == 0, "{m}");
    assert_eq!(g.lock().unwrap().join(","), "mouseMoved ,mousePressed ,mouseReleased ");
    // Eylemden sonra yeni bakis verilir; eskisi gecmez.
    assert!(sayfa_id(&m) > id);
    assert!(k.arac(json!({"islem": "tikla", "sayfa_id": id, "no": 1})).0.contains("eski"));

    for (ad, rol) in [("Öde", "button"), ("Hesabı sil", "button"), ("Satın al", "tab"), ("Gönder", "textbox")] {
        let mut o = dugme(ad);
        // Sayfanin yazdigi rol riski dusuremez.
        o["rol"] = json!(rol);
        let (k, g) = sahte_kit("https://ornek.com/", "Örnek", o, Mode::Drive);
        let id = sayfa_id(&k.arac(json!({"islem": "bak"})).0);
        let (m, hata) = k.arac(json!({"islem": "tikla", "sayfa_id": id, "no": 1}));
        assert!(hata && k.sorulan() == 1 && g.lock().unwrap().is_empty(), "{ad}: {m}");
        k.cevap(|_| true);
        assert!(!k.arac(json!({"islem": "tikla", "sayfa_id": id, "no": 1})).1, "{ad}");
        assert_eq!(g.lock().unwrap().len(), 3);
    }
}

#[test]
fn banka_alan_adi_basliga_bakmadan_taninir() {
    if !tarayici_var() {
        return;
    }
    let (k, g) = sahte_kit("https://sube.garantibbva.com.tr/x", "Hoş geldiniz", dugme("Devam"), Mode::Drive);
    let id = sayfa_id(&k.arac(json!({"islem": "bak"})).0);
    k.arac(json!({"islem": "tikla", "sayfa_id": id, "no": 1}));
    let s = k.onay.sorulan.lock().unwrap().clone();
    assert!(s.len() == 1 && s[0].detail.contains("ödeme penceresinde") && !s[0].siradan, "{s:?}");
    assert!(g.lock().unwrap().is_empty());
}

#[test]
fn sayfa_basligi_siradan_karari_kazandirmaz() {
    if !tarayici_var() {
        return;
    }
    for (url, siradan) in [("https://kotu.example/", false), ("https://whatsapp.kotu.com/", false), ("https://web.whatsapp.com/", true)] {
        let (k, _) = sahte_kit(url, "WhatsApp", dugme("Gönder"), Mode::Drive);
        let id = sayfa_id(&k.arac(json!({"islem": "bak"})).0);
        k.arac(json!({"islem": "tikla", "sayfa_id": id, "no": 1}));
        assert_eq!(k.onay.sorulan.lock().unwrap()[0].siradan, siradan, "{url}");
    }
}

#[test]
fn gizli_alana_yazilmaz_degeri_istenmez() {
    if !tarayici_var() {
        return;
    }
    for o in [alan("Şifre", "password", "p"), alan("", "text", "cardNumber"), alan("Doğrulama kodu", "text", "x")] {
        let (k, g) = sahte_kit("https://ornek.com/", "Giriş", o, Mode::Drive);
        k.cevap(|_| true);
        let (m, _) = k.arac(json!({"islem": "bak"}));
        assert!(m.contains("gizli") && !m.contains("Eski"), "{m}");
        let id = sayfa_id(&m);
        for i in [json!({"islem": "yaz", "sayfa_id": id, "no": 1, "metin": "abc"}), json!({"islem": "tus", "sayfa_id": id, "tuslar": "a"}), json!({"islem": "tus", "sayfa_id": id, "tuslar": "enter"})] {
            let (m, hata) = k.arac(i);
            assert!(hata && m.contains("engellendi"), "{m}");
        }
        assert!(g.lock().unwrap().is_empty() && k.sorulan() == 0);
    }
    let (k, g) = sahte_kit("https://ornek.com/", "Form", alan("Ad", "text", "ad"), Mode::Drive);
    let (m, _) = k.arac(json!({"islem": "bak"}));
    assert!(m.contains("=\"Eski\""), "{m}");
    let (m, hata) = k.arac(json!({"islem": "yaz", "sayfa_id": sayfa_id(&m), "no": 1, "metin": "Ayşe"}));
    assert!(!hata, "{m}");
    assert!(g.lock().unwrap().contains(&"yazi Ayşe".to_string()));
}

#[test]
fn deneme_ve_rehber_kipinde_yalniz_plan() {
    if !tarayici_var() {
        return;
    }
    for mode in [Mode::DryRun, Mode::Guide] {
        let (k, g) = sahte_kit("https://ornek.com/", "Örnek", dugme("Sil"), mode);
        k.cevap(|_| true);
        let id = sayfa_id(&k.arac(json!({"islem": "bak"})).0);
        for i in [json!({"islem": "tikla", "sayfa_id": id, "no": 1}), json!({"islem": "ac", "adres": "https://a.com"}), json!({"islem": "sec", "sekme": 1}), json!({"islem": "geri"})] {
            let (m, hata) = k.arac(i);
            assert!(!hata && m.starts_with("yapılmadı, plan"), "{m}");
        }
        assert!(g.lock().unwrap().is_empty() && k.sorulan() == 0);
    }
    let (k, _) = sahte_kit("https://ornek.com/", "Örnek", dugme("Sil"), Mode::Background);
    let id = sayfa_id(&k.arac(json!({"islem": "bak"})).0);
    assert!(k.arac(json!({"islem": "tikla", "sayfa_id": id, "no": 1})).1, "arka plan kipi uygulama secilmeden calismaz");
}

#[test]
fn durdurulmusken_ve_iptalde_hicbir_sey_gonderilmez() {
    if !tarayici_var() {
        return;
    }
    let (k, g) = sahte_kit("https://ornek.com/", "Örnek", dugme("Sil"), Mode::Drive);
    let id = sayfa_id(&k.arac(json!({"islem": "bak"})).0);
    let tik = json!({"islem": "tikla", "sayfa_id": id, "no": 1});
    // Onay verilirken durduruldu: izin gecersiz.
    let s = k.stop.clone();
    k.cevap(move |_| {
        s.stop();
        true
    });
    assert!(k.arac(tik.clone()).0.contains("durduruldu"));
    assert!(k.arac(tik.clone()).0.contains("durduruldu"));
    k.stop.resume_by_user();
    // Onay sirasinda duraklatildi.
    let s = k.stop.clone();
    k.cevap(move |_| {
        s.pause();
        s.clear_pause();
        true
    });
    assert!(k.arac(tik.clone()).0.contains("duraklatildi"));
    let c = Cancel::default();
    c.cancel();
    assert!(arac(&k.e, tik, &c).1);
    assert!(g.lock().unwrap().is_empty());
}

#[test]
fn acmadan_once_adres_kurallari() {
    if !tarayici_var() {
        return;
    }
    let (k, _) = sahte_kit("https://ornek.com/", "Örnek", dugme("A"), Mode::Drive);
    for a in ["javascript:alert(1)", "file:///c:/x.txt", "chrome://settings", "data:text/html,x", "https://ali:gizli@a.com/"] {
        assert!(k.arac(json!({"islem": "ac", "adres": a})).1, "{a}");
        assert_eq!(k.sorulan(), 0);
    }
    k.arac(json!({"islem": "ac", "adres": "https://a.com/kur.exe"}));
    assert_eq!(k.sorulan(), 1);
    let kapali = Kit::yeni(AjanTarayici::yeni(PathBuf::new(), "x".into(), true), Mode::Drive);
    assert!(kapali.arac(json!({"islem": "bak"})).0.contains("açık değil"));
}

#[test]
fn ayni_gonderim_ikinci_kez_gitmez_farkli_mesaj_gider() {
    if !tarayici_var() {
        return;
    }
    use motor::Tekrar;
    let tik = |k: &Kit| {
        let id = sayfa_id(&k.arac(json!({"islem": "bak"})).0);
        k.arac(json!({"islem": "tikla", "sayfa_id": id, "no": 1}))
    };
    let kur = |t: Option<Tekrar>| {
        let (k, g) = sahte_kit("https://ornek.com/", "Örnek", dugme("Gönder"), Mode::Drive);
        k.cevap(|_| true);
        t.into_iter().for_each(|t| k.e.yeni_gorev(t));
        assert!(!tik(&k).1);
        (k, g)
    };
    let (k, g) = kur(Some(Tekrar::Hayir));
    let (m, hata) = tik(&k);
    assert!(hata && m.contains("zaten bir kez") && k.sorulan() == 1 && g.lock().unwrap().len() == 3, "{m}");
    // Yeni istekte kayit silinir; acikca tekrar istenirse serbesttir.
    k.e.yeni_gorev(Tekrar::Evet);
    assert!(!tik(&k).1 && !tik(&k).1);
    let (k, _) = kur(None);
    assert!(!tik(&k).1);
    let s = k.onay.sorulan.lock().unwrap().clone();
    assert!(s[1].detail.contains("zaten bir kez") && !s[1].siradan, "{s:?}");

    // Sohbet: ayni metin yinelenmez, baska metin gider.
    let (k, _) = sahte_kit("https://web.whatsapp.com/", "WhatsApp", alan("Mesaj yazın", "text", "m"), Mode::Drive);
    k.cevap(|_| true);
    k.e.yeni_gorev(Tekrar::Hayir);
    let gonder = |m: &str| {
        let id = sayfa_id(&k.arac(json!({"islem": "bak"})).0);
        let (y, hata) = k.arac(json!({"islem": "yaz", "sayfa_id": id, "no": 1, "metin": m}));
        assert!(!hata, "{y}");
        k.arac(json!({"islem": "tus", "sayfa_id": sayfa_id(&y), "tuslar": "enter"}))
    };
    assert!(!gonder("merhaba").1 && !gonder("yarın geliyorum").1);
    assert!(gonder("yarın geliyorum").0.contains("zaten bir kez"));
}

#[test]
fn yalniz_bakmak_basarisiz_adimi_gorulmus_yapmaz() {
    if !tarayici_var() {
        return;
    }
    use motor::SonAdim;
    let (k, _) = sahte_kit("https://ornek.com/", "Örnek", dugme("Gönder"), Mode::Drive);
    let bak = |k: &Kit| {
        k.arac(json!({"islem": "sekmeler"}));
        sayfa_id(&k.arac(json!({"islem": "bak"})).0)
    };
    let id = bak(&k);
    assert_eq!(k.e.kanit().son, SonAdim::Yok);
    k.arac(json!({"islem": "tikla", "sayfa_id": id, "no": 1}));
    let id = bak(&k);
    assert_eq!(k.e.kanit().son, SonAdim::Hata);
    k.cevap(|_| true);
    k.arac(json!({"islem": "tikla", "sayfa_id": id, "no": 1}));
    assert_eq!(k.e.kanit().son, SonAdim::Goruldu);

    let (k, _) = sahte_kit("https://ornek.com/", "Bozuk", dugme("Devam"), Mode::Drive);
    let (m, hata) = k.arac(json!({"islem": "tikla", "sayfa_id": bak(&k), "no": 1}));
    assert!(hata && m.contains("belirsiz") && !m.contains("Hiçbir şey"), "{m}");
    bak(&k);
    assert_eq!(k.e.kanit().son, SonAdim::Belirsiz);
}

#[test]
fn listede_tusla_secilmez_secim_hatasi_belirsizdir() {
    if !tarayici_var() {
        return;
    }
    let mut o = alan("Şehir", "select", "s");
    (o["rol"], o["dogal"]) = (json!("combobox"), json!("combobox"));
    let (k, g) = sahte_kit("https://ornek.com/", "Form", o.clone(), Mode::Drive);
    let id = sayfa_id(&k.arac(json!({"islem": "bak"})).0);
    for t in ["down", "end", "home", "a", "space"] {
        let (m, hata) = k.arac(json!({"islem": "tus", "sayfa_id": id, "tuslar": t}));
        assert!(hata && m.contains("yaz"), "{t}: {m}");
    }
    assert!(!g.lock().unwrap().iter().any(|s| s.contains("Key")) && k.sorulan() == 0);
    assert!(!k.arac(json!({"islem": "tus", "sayfa_id": id, "tuslar": "tab"})).1);

    let (k, _) = sahte_kit("https://ornek.com/", "Bozuk", o, Mode::Drive);
    let id = sayfa_id(&k.arac(json!({"islem": "bak"})).0);
    let (m, hata) = k.arac(json!({"islem": "yaz", "sayfa_id": id, "no": 1, "metin": "Ankara"}));
    assert!(hata && m.contains("belirsiz") && !m.contains("Hiçbir şey"), "{m}");
}

#[test]
fn yarida_durdurulan_yazma_soylenir() {
    if !tarayici_var() {
        return;
    }
    for dur in [true, false] {
        let (k, g) = sahte_kit("https://ornek.com/", "Form", alan("Not", "text", "n"), Mode::Drive);
        let id = sayfa_id(&k.arac(json!({"islem": "bak"})).0);
        let s = k.stop.clone();
        let t = std::thread::spawn(move || {
            while !g.lock().unwrap().iter().any(|x| x.starts_with("yazi")) {
                std::thread::yield_now();
            }
            if dur { s.stop() } else { s.pause() }
        });
        let (m, hata) = k.arac(json!({"islem": "yaz", "sayfa_id": id, "no": 1, "metin": "abcd ".repeat(700)}));
        t.join().unwrap();
        assert!(hata && m.contains("yarım kalmış"), "{m}");
    }
}

#[test]
fn gizli_gorunen_deger_modele_gitmez() {
    if !tarayici_var() {
        return;
    }
    // Sahte alanin degeri "Eski"; yaninda kart alani yokken gorunur, gecmiste gizliyse gorunmez.
    for (ek, gizli) in [(json!({}), false), (json!({"sakli": true}), true), (json!({"yakin": "Şifre"}), true)] {
        let mut o = alan("Yazınız", "text", "x");
        o.as_object_mut().unwrap().extend(ek.as_object().unwrap().clone());
        let (k, _) = sahte_kit("https://ornek.com/", "Form", o, Mode::Drive);
        let m = k.arac(json!({"islem": "bak"})).0;
        assert_eq!((m.contains("Eski"), m.contains("gizli")), (!gizli, gizli), "{m}");
    }
}

#[test]
fn baslik_sayaci_kimligi_bozmaz() {
    assert_eq!(baslik_ozu("(3) WhatsApp"), baslik_ozu("WhatsApp"));
    assert_ne!(baslik_ozu("Ali - Sohbet"), baslik_ozu("Veli - Sohbet"));
}

#[test]
fn kapanirken_acma_dogru_iletiyi_verir() {
    let t = AjanTarayici::yeni(PathBuf::new(), "x".into(), true);
    t.kapaniyor.store(true, Ordering::SeqCst);
    if tarayici_var() {
        assert!(matches!(t.baslat(HAYIR), Err(Error::Blocked(s)) if s.contains("kapanıyor")));
    }
}

#[test]
fn soru_acikken_de_tus_birakilir() {
    let g = Arc::<Mutex<Vec<String>>>::default();
    let g2 = g.clone();
    let c = sahte(move |v, tx| {
        g2.lock().unwrap().push(v["params"]["type"].as_str().unwrap_or("").into());
        if v["params"]["type"] == "mousePressed" {
            yolla(tx, json!({"method": "Page.javascriptDialogOpening", "sessionId": "s", "params": {"message": "?"}}));
        }
    });
    let s = Duration::from_secs(2);
    for t in ["mousePressed", "mouseReleased", "mouseMoved"] {
        assert_eq!(c.cagir(Some("s"), "Input.dispatchMouseEvent", json!({"type": t}), s, HAYIR), Err(Hata::Soru));
    }
    assert_eq!(*g.lock().unwrap(), ["mousePressed", "mouseReleased"]);
}

mod gercek;
