//! Mikrofon dugmesi: dinler, yaziya cevirir ve yazilmis istek gibi cubuga verir.
//! Ajan sesli konusmaz; kullaniciyla yalniz yazili olarak iletisim kurar. Ses kaydi diske yazilmaz.
use arayuz::Ui;
use guvenlik::fold;
use ortak::{GuardState, StopToken};
use ses::kayit::{dinle_bitirilebilir, Ayar};
use ses::yazi::{bul, Yazici};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn sade(metin: &str) -> String {
    fold(metin).trim_matches(|c: char| !c.is_alphanumeric() && !c.is_whitespace()).trim().to_string()
}

/// Kullanici "dur" / "iptal" dediginde calisan gorevi aninda kesmek icin kontrol.
pub fn dur_komutu_mu(metin: &str) -> bool {
    matches!(sade(metin).as_str(), "dur" | "durdur" | "iptal" | "iptal et" | "birak" | "kes" | "stop" | "cancel")
}

/// "Kes" hem durdurma hem kesme (Ctrl+X) olabilir.
pub fn kes_mi(metin: &str) -> bool {
    sade(metin) == "kes"
}

/// Surekli dinleme (sohbet) modunu sesle kapatma komutlari.
pub fn sohbet_kapat_komutu_mu(metin: &str) -> bool {
    let f = fold(metin);
    let temiz = f.trim_matches(|c: char| !c.is_alphanumeric() && !c.is_whitespace()).trim();
    matches!(
        temiz,
        "sohbeti kapat" | "sohbeti bitir" | "dinlemeyi kapat" | "dinlemeyi durdur" | "sessiz ol" | "sus"
    )
}

/// Uyandirma sozcugu tanimliysa metnin basindan (istege bagli "hey/alo" ile) ayirir.
/// Eslesmezse `None` doner (cevre konusmasi yok sayilir).
pub fn uyandirma_ayikla(metin: &str, uyandirma: Option<&str>) -> Option<String> {
    let Some(ham_uy) = uyandirma.map(str::trim).filter(|s| !s.is_empty()) else {
        return Some(metin.trim().to_string());
    };
    let uy = fold(ham_uy);
    if uy.is_empty() {
        return Some(metin.trim().to_string());
    }
    // Orijinal metni noktalama/bosluktan ayirarak sozcuk baslangic indeksleriyle tara.
    let mut parcalar: Vec<(usize, usize, String)> = Vec::new();
    let mut i = 0;
    let bytes = metin.as_bytes();
    while i < bytes.len() {
        let ch = metin[i..].chars().next()?;
        if ch.is_alphanumeric() {
            let bas = i;
            while i < bytes.len() {
                let c = metin[i..].chars().next()?;
                if !c.is_alphanumeric() {
                    break;
                }
                i += c.len_utf8();
            }
            parcalar.push((bas, i, fold(&metin[bas..i])));
        } else {
            i += ch.len_utf8();
        }
    }
    let uy_parcalari: Vec<&str> = uy.split_whitespace().collect();
    if parcalar.len() < uy_parcalari.len() {
        return None;
    }
    let baslangic = if matches!(parcalar[0].2.as_str(), "hey" | "alo" | "merhaba") { 1 } else { 0 };
    if parcalar.len() < baslangic + uy_parcalari.len() {
        return None;
    }
    for (k, beklenen) in uy_parcalari.iter().enumerate() {
        if parcalar[baslangic + k].2 != *beklenen {
            return None;
        }
    }
    let son_idx = parcalar[baslangic + uy_parcalari.len() - 1].1;
    let kalan = metin[son_idx..]
        .trim_start_matches(|c: char| c.is_whitespace() || matches!(c, ',' | ':' | '.' | '!' | '?' | ';' | '-'))
        .trim();
    if kalan.is_empty() {
        None
    } else {
        Some(kalan.to_string())
    }
}

/// Whisper modeli bu kadar sure bosta kalirsa VRAM bosaltilir (~1,8 GB).
const VRAM_UYKU_SURESI: Duration = Duration::from_secs(900);
/// Surekli dinleme art arda bu kadar hatadan sonra kapanir.
const HATA_SINIRI: u32 = 3;

/// Surekli dinleme oturumu. Her acilis yeni numara alir; eski is parcacigi yenisinin yerine gecemez
/// ve yenisini kapatamaz.
#[derive(Default)]
struct Oturum {
    sira: AtomicU64,
    /// Acik oturumun numarasi; 0: kapali.
    acik: AtomicU64,
}

impl Oturum {
    /// Zaten acik oturum varsa `None`.
    fn ac(&self) -> Option<u64> {
        let no = self.sira.fetch_add(1, Ordering::SeqCst) + 1;
        self.acik.compare_exchange(0, no, Ordering::SeqCst, Ordering::SeqCst).ok().map(|_| no)
    }

    fn acik_mi(&self, no: u64) -> bool {
        self.acik.load(Ordering::SeqCst) == no
    }

    fn var_mi(&self) -> bool {
        !self.acik_mi(0)
    }

    /// Hangisi acikse kapatir.
    fn kapat(&self) -> bool {
        self.acik.swap(0, Ordering::SeqCst) != 0
    }

    /// Yalniz bu oturumu kapatir.
    fn bitir(&self, no: u64) -> bool {
        self.acik.compare_exchange(no, 0, Ordering::SeqCst, Ordering::SeqCst).is_ok()
    }
}

/// Dinleme dongusunun cubuktan kullandigi kisim.
trait Yuzey {
    fn say(&self, m: &str);
    fn notify(&self, m: &str);
    fn set_chat_mode(&self, acik: bool);
}
impl Yuzey for Ui {
    fn say(&self, m: &str) {
        Ui::say(self, m);
    }
    fn notify(&self, m: &str) {
        Ui::notify(self, m);
    }
    fn set_chat_mode(&self, acik: bool) {
        Ui::set_chat_mode(self, acik);
    }
}

type Bayrak<'a> = &'a dyn Fn() -> bool;

/// Mikrofon ve yazici; testte sahtesi verilir.
struct Kulak<'a> {
    /// (bitir, iptal) bayraklariyla kaydeder.
    dinle: &'a dyn Fn(Bayrak, Bayrak) -> Result<Option<Vec<f32>>, String>,
    cevir: &'a dyn Fn(&[f32]) -> Result<String, String>,
    /// Hatadan sonraki ilk bekleme; art arda hatada uzar.
    hata_molasi: Duration,
}

#[derive(Debug, PartialEq, Eq)]
enum Duyulan {
    Metin(String),
    Sessizlik,
    /// Dinlerken ya da yaziya cevrilirken iptal edildi, durduruldu.
    Birakildi,
}

pub struct Ses {
    dinliyor: AtomicBool,
    sohbet: Oturum,
    iptal: AtomicBool,
    bitir: AtomicBool,
    /// Ilk kullanimda yuklenir (~0,5 sn, ~600 MB bellek).
    yazici: Mutex<Option<Yazici>>,
    /// Whisper'in son kullanildigi an (bosta kalinca VRAM bosaltmak icin).
    son_kullanim: Mutex<Option<Instant>>,
}

impl Ses {
    pub fn new() -> Self {
        Ses {
            dinliyor: AtomicBool::new(false),
            sohbet: Oturum::default(),
            iptal: AtomicBool::new(false),
            bitir: AtomicBool::new(false),
            yazici: Mutex::new(None),
            son_kullanim: Mutex::new(None),
        }
    }

    pub fn dinliyor(&self) -> bool {
        self.dinliyor.load(Ordering::SeqCst)
    }

    /// Whisper modelini arka planda onceden yukler (ilk sesli komutta gecikme olmasin).
    pub fn onceden_yukle(&self) {
        let yuklu = {
            let mut y = self.yazici.lock().unwrap_or_else(|x| x.into_inner());
            if y.is_none() {
                if let Some((dll, model)) = bul() {
                    if let Ok(w) = Yazici::yukle(&dll, &model) {
                        *y = Some(w);
                    }
                }
            }
            y.is_some()
        };
        if yuklu {
            *self.son_kullanim.lock().unwrap_or_else(|x| x.into_inner()) = Some(Instant::now());
        }
    }

    /// Whisper yukluyse, aktif dinleme/sohbet yoksa ve 15 dakikadir kullanilmadiysa
    /// modeli bellekten dusurerek ~1,8 GB VRAM bosaltir; sonraki sesli komutta otomatik yuklenir.
    pub fn vram_uyut_gerekirse(&self) {
        if self.dinliyor() || self.sohbet.var_mi() {
            return;
        }
        let bosta_eski = {
            let son = self.son_kullanim.lock().unwrap_or_else(|x| x.into_inner());
            matches!(*son, Some(t) if t.elapsed() >= VRAM_UYKU_SURESI)
        };
        if !bosta_eski {
            return;
        }
        let mut y = match self.yazici.try_lock() {
            Ok(g) => g,
            Err(std::sync::TryLockError::Poisoned(p)) => p.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => return,
        };
        if y.is_none() || self.dinliyor() || self.sohbet.var_mi() {
            return;
        }
        let hala_eski = {
            let son = self.son_kullanim.lock().unwrap_or_else(|x| x.into_inner());
            matches!(*son, Some(t) if t.elapsed() >= VRAM_UYKU_SURESI)
        };
        if hala_eski {
            *y = None;
            drop(y);
            *self.son_kullanim.lock().unwrap_or_else(|x| x.into_inner()) = None;
        }
    }

    pub fn sus(&self) {
        self.iptal.store(true, Ordering::SeqCst);
        self.bitir.store(false, Ordering::SeqCst);
    }

    pub fn sohbet_ac_kapat(
        self: &Arc<Self>,
        ui: &Ui,
        stop: &StopToken,
        mesgul: &Arc<AtomicBool>,
        isler: &Sender<(String, bool)>,
    ) {
        if self.sohbet.var_mi() {
            self.sohbet_kapat(ui);
        } else {
            self.sohbet_baslat(ui, stop, mesgul, isler);
        }
    }

    /// API'siz eller serbest surekli dinleme dongusunu baslatir.
    pub fn sohbet_baslat(
        self: &Arc<Self>,
        ui: &Ui,
        stop: &StopToken,
        mesgul: &Arc<AtomicBool>,
        isler: &Sender<(String, bool)>,
    ) {
        let Some(no) = self.sohbet.ac() else { return };
        ui.set_chat_mode(true);
        ui.say("Sürekli dinleme açık. Konuşabilirsin; kapatmak için \"sohbeti kapat\" de.");
        let (s, u, stop, mesgul, isler) =
            (self.clone(), ui.clone(), stop.clone(), mesgul.clone(), isler.clone());
        let ok = std::thread::Builder::new().name("sohbet".into()).spawn(move || {
            let ayar = Ayar { baslama_bekle: Duration::from_secs(60), ..Ayar::default() };
            let kulak = Kulak {
                dinle: &|bitir, iptal| dinle_bitirilebilir(&ayar, bitir, iptal),
                cevir: &|pcm| s.yaziya_cevir(pcm),
                hata_molasi: Duration::from_secs(2),
            };
            s.sohbet_dongusu(no, &u, &stop, &mesgul, &isler, &kulak);
        });
        if ok.is_err() && self.sohbet.bitir(no) {
            ui.set_chat_mode(false);
        }
    }

    /// `no` numarali oturum acik kaldikca dinler.
    fn sohbet_dongusu(
        &self,
        no: u64,
        u: &dyn Yuzey,
        stop: &StopToken,
        mesgul: &AtomicBool,
        isler: &Sender<(String, bool)>,
        kulak: &Kulak,
    ) {
        let mut hata = 0;
        while self.sohbet.acik_mi(no) && stop.state() != GuardState::Stopped {
            // Gorev surerken mikrofon acilmaz.
            if mesgul.load(Ordering::SeqCst)
                || self.dinliyor.load(Ordering::SeqCst)
                || stop.state() != GuardState::Ready
            {
                std::thread::sleep(Duration::from_millis(80));
                continue;
            }
            if self.dinliyor.swap(true, Ordering::SeqCst) {
                continue;
            }
            self.iptal.store(false, Ordering::SeqCst);
            self.bitir.store(false, Ordering::SeqCst);
            let sonuc = self.dinle_ve_cevir(u, stop, &|| self.sohbet.acik_mi(no), kulak);
            self.dinliyor.store(false, Ordering::SeqCst);
            if !self.sohbet.acik_mi(no) || stop.state() == GuardState::Stopped {
                break;
            }
            let m = match sonuc {
                Ok(d) => {
                    hata = 0;
                    match d {
                        Duyulan::Metin(m) if !m.is_empty() => m,
                        _ => continue,
                    }
                }
                Err(e) => {
                    hata += 1;
                    if hata >= HATA_SINIRI {
                        if self.sohbet.bitir(no) {
                            u.set_chat_mode(false);
                            u.notify(&format!("{e}\nSürekli dinleme kapatıldı."));
                        }
                        break;
                    }
                    u.say(&e);
                    std::thread::sleep(kulak.hata_molasi * hata);
                    continue;
                }
            };
            // Uyandirma sozcugu olmadan da durdurulabilir ve kapatilabilir.
            let komut = if dur_komutu_mu(&m) || sohbet_kapat_komutu_mu(&m) {
                m
            } else {
                let uy = crate::ayarlar::Ayarlar::yukle().uyandirma;
                // Uyandirma sozcugu gecmedi: cevre konusmasi yok sayilir.
                let Some(k) = uyandirma_ayikla(&m, uy.as_deref()) else { continue };
                k
            };
            if dur_komutu_mu(&komut) {
                stop.stop();
                self.sohbet_bitir(no, u);
                u.notify("Durduruldu.");
                break;
            }
            if sohbet_kapat_komutu_mu(&komut) {
                self.sohbet_bitir(no, u);
                break;
            }
            u.say(&format!("Duydum: {komut}"));
            if isler.send((komut, true)).is_err() {
                break;
            }
            // Cubuk is parcaciginin gorevi almasi icin kisa bekleme.
            std::thread::sleep(Duration::from_millis(250));
        }
        // Bu arada yeni oturum acildiysa onun durumuna dokunulmaz.
        if self.sohbet.bitir(no) {
            u.set_chat_mode(false);
        }
    }

    fn sohbet_bitir(&self, no: u64, u: &dyn Yuzey) {
        if self.sohbet.bitir(no) {
            u.set_chat_mode(false);
            u.say("Sürekli dinleme kapatıldı.");
        }
    }

    /// `dinliyor` alinmisken cagrilir. Yaziya cevirme surerken gelen iptal ve durdurma da gecerlidir.
    fn dinle_ve_cevir(&self, u: &dyn Yuzey, stop: &StopToken, gecerli: Bayrak, kulak: &Kulak) -> Result<Duyulan, String> {
        let birakildi =
            || self.iptal.load(Ordering::SeqCst) || !gecerli() || stop.state() == GuardState::Stopped;
        let pcm = (kulak.dinle)(&|| self.bitir.load(Ordering::SeqCst), &birakildi);
        if birakildi() {
            return Ok(Duyulan::Birakildi);
        }
        let Some(pcm) = pcm? else { return Ok(Duyulan::Sessizlik) };
        u.say("Yazıya çevriliyor…");
        let metin = (kulak.cevir)(&pcm);
        if birakildi() {
            return Ok(Duyulan::Birakildi);
        }
        Ok(Duyulan::Metin(metin?))
    }

    pub fn sohbet_kapat(&self, ui: &Ui) {
        let acikti = self.sohbet.kapat();
        self.iptal.store(true, Ordering::SeqCst);
        ui.set_chat_mode(false);
        if acikti {
            ui.say("Sürekli dinleme kapatıldı.");
        }
    }

    /// Dinliyorsa iptal eder; degilse dinlemeye baslar.
    pub fn dinle_ya_da_birak(self: &Arc<Self>, ui: &Ui, stop: &StopToken, isler: &Sender<(String, bool)>) {
        if self.dinliyor.load(Ordering::SeqCst) {
            self.iptal.store(true, Ordering::SeqCst);
            return;
        }
        self.basili_baslat(ui, stop, isler);
    }

    /// Dinlemeye baslar (zaten dinliyorsa islem yapmaz).
    pub fn basili_baslat(self: &Arc<Self>, ui: &Ui, stop: &StopToken, isler: &Sender<(String, bool)>) {
        if self.dinliyor.swap(true, Ordering::SeqCst) {
            return;
        }
        self.iptal.store(false, Ordering::SeqCst);
        self.bitir.store(false, Ordering::SeqCst);
        let (s, ui, stop, isler) = (self.clone(), ui.clone(), stop.clone(), isler.clone());
        let is = std::thread::Builder::new().name("dinle".into()).spawn(move || {
            ui.say("Dinliyorum…");
            let sonuc = s.duy(&ui, &stop);
            s.dinliyor.store(false, Ordering::SeqCst);
            match sonuc {
                Ok(metin) if dur_komutu_mu(&metin) => {
                    stop.stop();
                    ui.notify("Durduruldu.");
                }
                Ok(metin) => {
                    ui.say(&format!("Duydum: {metin}"));
                    let _ = isler.send((metin, true));
                }
                Err(e) => ui.notify(&e),
            }
        });
        if is.is_err() {
            self.dinliyor.store(false, Ordering::SeqCst);
        }
    }

    /// Basili tutma birakilinca kaydi sessizlik beklemeden bitirip yaziya cevirir.
    pub fn basili_bitir(&self) {
        if self.dinliyor.load(Ordering::SeqCst) {
            self.bitir.store(true, Ordering::SeqCst);
        }
    }

    fn duy(&self, ui: &Ui, stop: &StopToken) -> Result<String, String> {
        let kulak = Kulak {
            dinle: &|bitir, iptal| dinle_bitirilebilir(&Ayar::default(), bitir, iptal),
            cevir: &|pcm| self.yaziya_cevir(pcm),
            hata_molasi: Duration::ZERO,
        };
        match self.dinle_ve_cevir(ui, stop, &|| true, &kulak)? {
            Duyulan::Birakildi => Err("Dinleme bırakıldı.".into()),
            Duyulan::Sessizlik => Err("Ses duyulmadı.".into()),
            Duyulan::Metin(m) if m.is_empty() => Err("Anlayamadım, yeniden dener misin?".into()),
            Duyulan::Metin(m) => Ok(m),
        }
    }

    fn yaziya_cevir(&self, pcm: &[f32]) -> Result<String, String> {
        *self.son_kullanim.lock().unwrap_or_else(|x| x.into_inner()) = Some(Instant::now());
        let mut y = self.yazici.lock().unwrap_or_else(|x| x.into_inner());
        if y.is_none() {
            let (dll, model) = bul().ok_or("Ses modeli ya da ajan_ses.dll bulunamadı.")?;
            *y = Some(Yazici::yukle(&dll, &model)?);
        }
        let sonuc =
            y.as_mut().map_or(Ok(String::new()), |y| y.yaziya(pcm).map(|m| crate::sozluk::duzelt(&m)));
        drop(y);
        *self.son_kullanim.lock().unwrap_or_else(|x| x.into_inner()) = Some(Instant::now());
        sonuc
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dur_komutu_taninir() {
        for s in ["dur", "Dur!", "DURDUR.", "iptal", "İptal et", "bırak", "stop", "  dur  "] {
            assert!(dur_komutu_mu(s), "{s}");
        }
        for s in ["durum ne", "müziği durdur", "durdurma düğmesine bas", "not defterini aç"] {
            assert!(!dur_komutu_mu(s), "{s}");
        }
    }

    #[test]
    fn sohbet_kapat_taninir() {
        for s in ["sohbeti kapat", "Sohbeti bitir.", "Dinlemeyi kapat!", "sessiz ol", "sus"] {
            assert!(sohbet_kapat_komutu_mu(s), "{s}");
        }
        for s in ["sohbet aç", "not defterini kapat"] {
            assert!(!sohbet_kapat_komutu_mu(s), "{s}");
        }
    }

    #[test]
    fn uyandirma_sozcugu_ayiklanir() {
        assert_eq!(uyandirma_ayikla("not defterini aç", None), Some("not defterini aç".into()));
        assert_eq!(
            uyandirma_ayikla("Ajan, not defterini aç", Some("ajan")),
            Some("not defterini aç".into())
        );
        assert_eq!(
            uyandirma_ayikla("Hey ajan: aşağı kaydır", Some("ajan")),
            Some("aşağı kaydır".into())
        );
        assert_eq!(uyandirma_ayikla("odadaki başka konuşma", Some("ajan")), None);
        assert_eq!(uyandirma_ayikla("ajan", Some("ajan")), None);
    }

    #[derive(Default)]
    struct SahteYuzey(Mutex<Vec<String>>);
    impl Yuzey for SahteYuzey {
        fn say(&self, m: &str) {
            self.0.lock().unwrap().push(format!("say {m}"));
        }
        fn notify(&self, m: &str) {
            self.0.lock().unwrap().push(format!("bildir {m}"));
        }
        fn set_chat_mode(&self, acik: bool) {
            self.0.lock().unwrap().push(format!("kip {acik}"));
        }
    }

    #[test]
    fn ceviri_surerken_iptal_edilen_metin_gonderilmez() {
        let ses = Ses::new();
        let stop = StopToken::new();
        let u = SahteYuzey::default();
        let duy = |cevir: &dyn Fn(&[f32]) -> Result<String, String>| {
            ses.iptal.store(false, Ordering::SeqCst);
            let kulak = Kulak { dinle: &|_, _| Ok(Some(vec![0.0; 8])), cevir, hata_molasi: Duration::ZERO };
            ses.dinle_ve_cevir(&u, &stop, &|| true, &kulak)
        };
        assert_eq!(duy(&|_| Ok("aç".into())), Ok(Duyulan::Metin("aç".into())));
        assert_eq!(
            duy(&|_| {
                ses.sus();
                Ok("dosyayı sil".into())
            }),
            Ok(Duyulan::Birakildi)
        );
        assert_eq!(
            duy(&|_| {
                stop.stop();
                Ok("dosyayı sil".into())
            }),
            Ok(Duyulan::Birakildi)
        );
    }

    #[test]
    fn surekli_dinleme_mikrofon_hatasinda_bir_kez_bildirip_kapanir() {
        let ses = Ses::new();
        let u = SahteYuzey::default();
        let (tx, _rx) = std::sync::mpsc::channel();
        let deneme = std::cell::Cell::new(0);
        let kulak = Kulak {
            dinle: &|_, _| {
                deneme.set(deneme.get() + 1);
                assert!(deneme.get() < 20, "sonsuz deneme");
                Err("Mikrofon açılamadı.".into())
            },
            cevir: &|_| unreachable!(),
            hata_molasi: Duration::ZERO,
        };
        let no = ses.sohbet.ac().unwrap();
        ses.sohbet_dongusu(no, &u, &StopToken::new(), &AtomicBool::new(false), &tx, &kulak);
        assert_eq!(deneme.get(), HATA_SINIRI);
        assert!(!ses.sohbet.var_mi() && !ses.dinliyor());
        let k = u.0.lock().unwrap();
        assert_eq!(k.iter().filter(|m| m.starts_with("bildir")).count(), 1, "{k:?}");
        assert!(k.iter().any(|m| m == "kip false") && k.iter().any(|m| m.contains("kapatıldı")), "{k:?}");
    }

    #[test]
    fn kapat_ac_yarisinda_eski_oturum_yenisine_karismaz() {
        let ses = Ses::new();
        let u = SahteYuzey::default();
        let (tx, rx) = std::sync::mpsc::channel();
        let eski = ses.sohbet.ac().unwrap();
        assert_eq!(ses.sohbet.ac(), None, "ikinci dongu acilmamali");
        let yeni = std::cell::Cell::new(0);
        // Eski dongu yaziya cevirirken kullanici kapatip yeniden acar.
        let kulak = Kulak {
            dinle: &|_, _| Ok(Some(vec![0.0; 8])),
            cevir: &|_| {
                assert_eq!(yeni.get(), 0, "eski dongu dinlemeyi surdurdu");
                assert!(ses.sohbet.kapat());
                yeni.set(ses.sohbet.ac().unwrap());
                Ok("eski komut".into())
            },
            hata_molasi: Duration::ZERO,
        };
        ses.sohbet_dongusu(eski, &u, &StopToken::new(), &AtomicBool::new(false), &tx, &kulak);
        assert!(ses.sohbet.acik_mi(yeni.get()), "yeni oturum acik kalmali");
        assert!(rx.try_recv().is_err(), "kapatilan oturumun komutu gitmemeli");
        assert!(!u.0.lock().unwrap().iter().any(|m| m.starts_with("kip")));
    }

    #[test]
    fn vram_uyut_yuklu_degilken_guvenli() {
        let ses = Ses::new();
        ses.vram_uyut_gerekirse();
        *ses.son_kullanim.lock().unwrap() = Some(Instant::now() - Duration::from_secs(1000));
        ses.vram_uyut_gerekirse();
        assert!(ses.yazici.lock().unwrap().is_none());
    }
}
