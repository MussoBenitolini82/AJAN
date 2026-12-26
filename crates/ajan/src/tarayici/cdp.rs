//! DevTools iletileri: NUL ile ayrilan JSON. Tasiyici boru; testte sahtesi takilir.
use motor::dis::Kes;
use ortak::Error;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{sync_channel, RecvTimeoutError, SyncSender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Sayfa sonsuz veri uretip bellegi doldurmasin.
const EN_COK_ILETI: usize = 32 << 20;
const DILIM: Duration = Duration::from_millis(15);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Hata {
    Koptu,
    Zaman,
    /// Durdurma, duraklatma ya da iptal.
    Kes(Error),
    /// Sayfada alert/confirm acik: yanitlanana dek sayfa cevap vermez.
    Soru,
    Yanit(String),
}
impl From<Hata> for Error {
    fn from(h: Hata) -> Error {
        match h {
            Hata::Koptu => Error::NotFound("Ajan tarayıcısı kapandı; islem \"ac\" ile yeniden aç".into()),
            Hata::Zaman => Error::Timeout,
            Hata::Kes(e) => e,
            Hata::Soru => Error::Blocked(
                "sayfada yanıt bekleyen bir soru penceresi var; esc iptal eder, kabul etmek kullanıcının işi".into(),
            ),
            Hata::Yanit(s) => Error::Os(s),
        }
    }
}
pub type Sonuc<T> = Result<T, Hata>;

#[derive(Default)]
struct Durum {
    bekleyen: HashMap<u64, SyncSender<Result<Value, String>>>,
    /// oturum -> soru metni
    soru: HashMap<String, String>,
    /// Yuklenmesi suren cerceveler.
    yuklenen: HashSet<String>,
    ayrilan: HashSet<String>,
}

#[derive(Default)]
struct Ortak {
    durum: Mutex<Durum>,
    koptu: AtomicBool,
}
impl Ortak {
    fn kilit(&self) -> MutexGuard<'_, Durum> {
        self.durum.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn isle(&self, v: Value) {
        if let Some(id) = v["id"].as_u64() {
            if let Some(tx) = self.kilit().bekleyen.remove(&id) {
                let r = match v.get("error") {
                    Some(e) => Err(e["message"].as_str().unwrap_or("bilinmeyen hata").chars().take(200).collect()),
                    None => Ok(v["result"].clone()),
                };
                let _ = tx.try_send(r);
            }
            return;
        }
        let p = &v["params"];
        let metin = |v: &Value| v.as_str().unwrap_or_default().to_string();
        let oturum = metin(&v["sessionId"]);
        let mut d = self.kilit();
        match v["method"].as_str().unwrap_or_default() {
            "Page.javascriptDialogOpening" => {
                let m = p["message"].as_str().unwrap_or_default().chars().take(300).collect();
                d.soru.insert(oturum, m);
            }
            "Page.javascriptDialogClosed" => {
                d.soru.remove(&oturum);
            }
            "Page.frameStartedLoading" => {
                d.yuklenen.insert(metin(&p["frameId"]));
            }
            "Page.frameStoppedLoading" | "Page.frameDetached" => {
                d.yuklenen.remove(p["frameId"].as_str().unwrap_or_default());
            }
            "Target.detachedFromTarget" => {
                let o = metin(&p["sessionId"]);
                d.soru.remove(&o);
                d.ayrilan.insert(o);
            }
            _ => {}
        }
    }

    fn oku(&self, mut r: impl Read) {
        let (mut buf, mut ileti) = (vec![0u8; 1 << 16], Vec::new());
        'son: while let Ok(n) = r.read(&mut buf) {
            if n == 0 {
                break;
            }
            let mut kalan = &buf[..n];
            while let Some(i) = kalan.iter().position(|b| *b == 0) {
                ileti.extend_from_slice(&kalan[..i]);
                kalan = &kalan[i + 1..];
                if let Ok(v) = serde_json::from_slice(&ileti) {
                    self.isle(v);
                }
                ileti.clear();
            }
            ileti.extend_from_slice(kalan);
            if ileti.len() > EN_COK_ILETI {
                break 'son;
            }
        }
        self.koptu.store(true, Ordering::SeqCst);
        // Bekleyenler hemen "koptu" gorsun.
        self.kilit().bekleyen.clear();
    }
}

pub struct Cdp {
    yaz: Mutex<Box<dyn Write + Send>>,
    ortak: Arc<Ortak>,
    no: AtomicU64,
}
impl Cdp {
    pub fn yeni(oku: impl Read + Send + 'static, yaz: impl Write + Send + 'static) -> std::io::Result<Self> {
        let ortak = Arc::<Ortak>::default();
        let o = ortak.clone();
        std::thread::Builder::new().name("tarayici-oku".into()).spawn(move || o.oku(oku))?;
        Ok(Cdp { yaz: Mutex::new(Box::new(yaz)), ortak, no: AtomicU64::new(1) })
    }

    pub fn koptu(&self) -> bool {
        self.ortak.koptu.load(Ordering::SeqCst)
    }

    pub fn soru(&self, oturum: &str) -> Option<String> {
        self.ortak.kilit().soru.get(oturum).cloned()
    }

    pub fn yukleniyor(&self, cerceve: &str) -> bool {
        self.ortak.kilit().yuklenen.contains(cerceve)
    }

    pub fn ayrildi(&self, oturum: &str) -> bool {
        self.ortak.kilit().ayrilan.contains(oturum)
    }

    /// Cevabi bekler; `kes` hata verirse, sure dolarsa, baglanti koparsa ya da sayfa soru acarsa hemen doner.
    pub fn cagir(&self, oturum: Option<&str>, yontem: &str, params: Value, sure: Duration, kes: Kes) -> Sonuc<Value> {
        kes().map_err(Hata::Kes)?;
        let soru_acik = || yontem != "Page.handleJavaScriptDialog" && oturum.is_some_and(|o| self.soru(o).is_some());
        // Basili tus, araya soru penceresi girse de birakilir.
        let birakma = matches!(params["type"].as_str(), Some("mouseReleased" | "keyUp"));
        if soru_acik() && !birakma {
            return Err(Hata::Soru);
        }
        let id = self.no.fetch_add(1, Ordering::SeqCst);
        let mut v = json!({"id": id, "method": yontem, "params": params});
        if let Some(o) = oturum {
            v["sessionId"] = json!(o);
        }
        let mut bayt = v.to_string().into_bytes();
        bayt.push(0);
        let (tx, rx) = sync_channel(1);
        self.ortak.kilit().bekleyen.insert(id, tx);
        let birak = |h| {
            self.ortak.kilit().bekleyen.remove(&id);
            Err(h)
        };
        if self.koptu() {
            return birak(Hata::Koptu);
        }
        {
            let mut y = self.yaz.lock().unwrap_or_else(|e| e.into_inner());
            if y.write_all(&bayt).and_then(|_| y.flush()).is_err() {
                return birak(Hata::Koptu);
            }
        }
        let bitis = Instant::now() + sure;
        loop {
            match rx.recv_timeout(DILIM) {
                Ok(r) => return r.map_err(Hata::Yanit),
                Err(RecvTimeoutError::Disconnected) => return Err(Hata::Koptu),
                Err(RecvTimeoutError::Timeout) => {}
            }
            if let Err(e) = kes() {
                return birak(Hata::Kes(e));
            }
            if soru_acik() {
                return birak(Hata::Soru);
            }
            // Kapanan sekme cevap vermez; ayrilmadan once gelen cevap yine alinir.
            if oturum.is_some_and(|o| self.ayrildi(o)) {
                return rx.try_recv().map_or_else(|_| birak(Hata::Yanit("sekme kapandı".into())), |r| r.map_err(Hata::Yanit));
            }
            if Instant::now() > bitis {
                return birak(Hata::Zaman);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ilk okumada iletiyi verir, sonra tarayici acikmis gibi bekler.
    struct Boru(Option<Vec<u8>>);
    impl Read for Boru {
        fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
            std::thread::sleep(Duration::from_millis(if self.0.is_some() { 60 } else { 5000 }));
            let v = self.0.take().unwrap_or_default();
            b[..v.len()].copy_from_slice(&v);
            Ok(v.len())
        }
    }

    #[test]
    fn kapanan_sekme_sureyi_doldurmaz() {
        let ayrildi = br#"{"method":"Target.detachedFromTarget","params":{"sessionId":"s1"}}"#;
        let c = Cdp::yeni(Boru(Some([&ayrildi[..], b"\0"].concat())), std::io::sink()).unwrap();
        let bas = Instant::now();
        let r = c.cagir(Some("s1"), "Page.navigate", json!({}), Duration::from_secs(4), &|| Ok(()));
        assert!(matches!(r, Err(Hata::Yanit(m)) if m.contains("kapandı")) && bas.elapsed() < Duration::from_secs(2));
        // Baska sekmenin istegi etkilenmez.
        let r = c.cagir(Some("s2"), "Page.navigate", json!({}), Duration::from_millis(200), &|| Ok(()));
        assert!(matches!(r, Err(Hata::Zaman)));
    }
}
