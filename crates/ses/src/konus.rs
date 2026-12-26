//! Türkçe metin seslendirme modülü (Windows EMA / Piper / SAPI 5, macOS `say`).
//! Dosya: `crates/ses/src/konus.rs`

#[cfg(windows)]
use std::io::Write;
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
#[cfg(windows)]
use std::process::{Command, Stdio};
#[cfg(windows)]
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
#[cfg(windows)]
use std::sync::{mpsc, Arc};
use std::sync::Mutex;
#[cfg(windows)]
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

#[cfg(windows)]
use windows::core::{w, PCWSTR};
#[cfg(windows)]
use windows::Win32::Foundation::FALSE;
#[cfg(windows)]
use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT, SND_PURGE};
#[cfg(windows)]
use windows::Win32::Media::Speech::{
    SPRS_DONE, SPVOICESTATUS,
    IEnumSpObjectTokens, ISpObjectToken, ISpObjectTokenCategory, ISpVoice, SpObjectTokenCategory,
    SpVoice, SPCAT_VOICES, SPF_ASYNC, SPF_IS_NOT_XML, SPF_PURGEBEFORESPEAK,
};
#[cfg(windows)]
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED,
};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
#[cfg(windows)]
static WAV_SAYAC: AtomicU64 = AtomicU64::new(1);

/// Son seslendirilen metin ve bittigi (tahmini) an; None: suruyor.
static SOYLENEN: Mutex<Option<(String, Option<Instant>)>> = Mutex::new(None);

/// Varsayilan cikis kulaklik mi: oyleyse mikrofon Ajan'in sesini duymaz.
static KULAKLIK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Kulaklik sayilan cikistan ses mikrofona geliyor (jaka takili hoparlor).
static YANKILI: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Mikrofonda Ajan'in kendi sozu duyuldu: cikis bundan sonra hoparlor sayilir.
pub fn yanki_duyuldu() {
    YANKILI.store(true, std::sync::atomic::Ordering::SeqCst);
}

/// Ajan'in sesli okudugu metin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Soylenen {
    pub metin: String,
    /// Bittiginden beri gecen sure; None: hala okunuyor.
    pub gecen: Option<Duration>,
    pub kulaklik: bool,
}

/// Su anda ya da en cok `pay` once seslendirilen metin: mikrofon onu kullanicinin sozu sanmasin.
pub fn soylenen(pay: Duration) -> Option<Soylenen> {
    let s = SOYLENEN.lock().unwrap_or_else(|e| e.into_inner());
    let (m, bitis) = s.as_ref()?;
    let gecen = bitis.map(|b| b.elapsed());
    gecen.is_none_or(|g| g < pay).then(|| Soylenen {
        metin: m.clone(),
        gecen,
        kulaklik: KULAKLIK.load(std::sync::atomic::Ordering::SeqCst) && !YANKILI.load(std::sync::atomic::Ordering::SeqCst),
    })
}

#[cfg_attr(not(any(windows, target_os = "macos", test)), allow(dead_code))]
/// Calinan sesin 40 ms'lik duzeyleri ve duyulacaklari an: yuzun agzi sozle birlikte oynasin.
type Zarf = std::collections::VecDeque<(Instant, f32)>;
static ZARF: Mutex<Zarf> = Mutex::new(Zarf::new());
const ZARF_ADIM: Duration = Duration::from_millis(40);

/// Ajan sesli okuyorsa o anki ses duzeyi (0-1).
pub fn konusma_duzeyi() -> Option<f32> {
    if !matches!(SOYLENEN.lock().unwrap_or_else(|e| e.into_inner()).as_ref(), Some((_, None))) {
        return None;
    }
    Some(zarf_duzeyi(&mut ZARF.lock().unwrap_or_else(|e| e.into_inner()), Instant::now()))
}

fn zarf_duzeyi(z: &mut Zarf, simdi: Instant) -> f32 {
    while z.front().is_some_and(|(t, _)| *t + ZARF_ADIM <= simdi) {
        z.pop_front();
    }
    match z.front() {
        Some((t, d)) if *t <= simdi => *d,
        Some(_) => 0.0,
        // Yedek sesin dalgasi bilinmez, EMA'nin cumle arasi da buraya duser.
        None => 0.12,
    }
}

/// 16 bit tek kanal ses `bas` aninda duyulmaya baslayacak.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn zarf_ekle(z: &mut Zarf, ses: &[u8], hiz: u32, bas: Instant, simdi: Instant) {
    let n = (hiz as usize * ZARF_ADIM.as_millis() as usize / 1000).max(1) * 2;
    z.retain(|(t, _)| *t + ZARF_ADIM > simdi);
    for (i, p) in ses.chunks(n).enumerate() {
        let (kare, adet) = p.chunks_exact(2).fold((0.0f32, 0.0f32), |(k, a), b| {
            let v = f32::from(i16::from_le_bytes([b[0], b[1]])) / 32768.0;
            (k + v * v, a + 1.0)
        });
        z.push_back((bas + ZARF_ADIM * i as u32, ((kare / adet.max(1.0)).sqrt() * 5.0).min(1.0)));
    }
}

fn soylenen_yaz(metin: &str, bitis: Option<Instant>) {
    *SOYLENEN.lock().unwrap_or_else(|e| e.into_inner()) = Some((metin.to_string(), bitis));
}

#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn soylenen_bitti() {
    if let Some((_, b @ None)) = SOYLENEN.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        *b = Some(Instant::now());
    }
}

/// Yerel Piper (sinir agi) TTS yapilandirmasi.
#[derive(Debug, Clone)]
pub struct PiperAyar {
    pub exe: PathBuf,
    pub model: PathBuf,
}

/// Bilgisayardaki yerel Piper calistirilabilirini ve Turkce `.onnx` modelini arar.
pub fn piper_bul(ozel_exe: Option<&Path>, ozel_model: Option<&Path>) -> Option<PiperAyar> {
    let exe_env = std::env::var_os("AJAN_PIPER").map(PathBuf::from);
    let model_env = std::env::var_os("AJAN_PIPER_MODEL").map(PathBuf::from);
    let kok = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf));

    let mut exe_adaylari: Vec<PathBuf> = Vec::new();
    if let Some(p) = ozel_exe {
        exe_adaylari.push(p.to_path_buf());
    }
    if let Some(p) = exe_env {
        exe_adaylari.push(p);
    }
    if let Some(ref k) = kok {
        exe_adaylari.push(k.join("piper.exe"));
        exe_adaylari.push(k.join("piper").join("piper.exe"));
        exe_adaylari.push(k.join("piper"));
        if let Some(u) = k.parent() {
            exe_adaylari.push(u.join("piper").join("piper.exe"));
            exe_adaylari.push(u.join("piper").join("piper"));
        }
    }

    let exe = exe_adaylari.into_iter().find(|p| p.is_file())?;

    let mut model_adaylari: Vec<PathBuf> = Vec::new();
    if let Some(p) = ozel_model {
        model_adaylari.push(p.to_path_buf());
    }
    if let Some(p) = model_env {
        model_adaylari.push(p);
    }
    if let Some(ref k) = kok {
        model_adaylari.push(k.join("tr_TR-dfki-medium.onnx"));
        model_adaylari.push(k.join("modeller").join("piper").join("tr_TR-dfki-medium.onnx"));
        if let Some(u) = k.parent() {
            model_adaylari.push(u.join("modeller").join("piper").join("tr_TR-dfki-medium.onnx"));
            model_adaylari.push(u.join("modeller").join("tr_TR-dfki-medium.onnx"));
        }
    }

    let model = model_adaylari.into_iter().find(|p| p.is_file())?;
    Some(PiperAyar { exe, model })
}

/// Seslendirilecek metin için üst karakter sınırı.
const AZAMI_KARAKTER: usize = 2000;

/// Windows 11 OneCore seslerinin kayıt defteri kategorisi ("Microsoft Tolga" vb.).
#[cfg(windows)]
const ONECORE_SES_KATEGORISI: PCWSTR =
    w!("HKEY_LOCAL_MACHINE\\SOFTWARE\\Microsoft\\Speech_OneCore\\Voices");

/// Türkçe LCID (0x041F) için SAPI öznitelik süzgeçleri. OneCore "041f" yazar ve SAPI metin
/// olarak karşılaştırır: "41F" Tolga'yı bulmaz.
#[cfg(windows)]
const TURKCE_DIL_OZNITELIKLERI: [PCWSTR; 3] = [w!("Language=041f"), w!("Language=41f"), w!("Language=41F")];

/// Yeni metin okuma bayrakları: beklemez, önceki konuşmayı keser, XML yorumlamaz.
#[cfg(windows)]
const KONUSMA_BAYRAKLARI: u32 =
    (SPF_ASYNC.0 as u32) | (SPF_PURGEBEFORESPEAK.0 as u32) | (SPF_IS_NOT_XML.0 as u32);

/// `SOYLENEN`e yazan testler birbirini bozmasin.
#[cfg(test)]
static SIRA: Mutex<()> = Mutex::new(());

/// Mevcut konuşmayı anında kesme bayrakları.
#[cfg(windows)]
const SUSMA_BAYRAKLARI: u32 = (SPF_ASYNC.0 as u32) | (SPF_PURGEBEFORESPEAK.0 as u32);

#[cfg(windows)]
mod win_impl {
    use super::*;
    use crate::dalga::{Cikis, Dalga};
    use crate::ema::{self, Durum, Ema};
    use std::collections::VecDeque;
    use windows::Win32::Media::Audio::{
        eConsole, eRender, Headphones, Headset, IMMDeviceEnumerator, MMDeviceEnumerator, PKEY_AudioEndpoint_FormFactor,
    };
    use windows::Win32::System::Com::STGM_READ;
enum Komut {
    Soyle(String),
    /// Suren sozu kesmeden ardina ekler.
    Ekle(String),
    Sus,
    /// EMA'dan haber var.
    Uyan,
    Kapat,
}

/// Arka plan iş parçacığında COM ömrünü yöneten RAII koruyucusu.
struct ComKoruyucu;

impl ComKoruyucu {
    fn baslat() -> Result<Self, String> {
        // Mesaj döngüsü olmayan iş parçacığında kilitlenme yaşamamak için MTA kullanılır.
        // windows 0.58'de CoInitializeEx doğrudan HRESULT döndürür; S_OK ve S_FALSE başarılıdır.
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        hr.ok()
            .map(|()| Self)
            .map_err(|e| format!("COM başlatılamadı: {e}"))
    }
}

impl Drop for ComKoruyucu {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

/// Windows SAPI 5 ile eşzamansız Türkçe seslendirme yapan konuşmacı.
///
/// `Mutex<Option<mpsc::Sender<_>>>` ve `Option<JoinHandle<()>>` sayesinde `Send + Sync` uygular.
pub struct Konusmaci {
    /// Secilen sesin adi (or. "Microsoft Tolga"); bilinemezse bos.
    pub ad: String,
    konusuyor: Arc<AtomicBool>,
    gonderici: Mutex<Option<mpsc::Sender<Komut>>>,
    is_parcacigi: Option<JoinHandle<()>>,
}

impl Konusmaci {
    /// Kendi iş parçacığını başlatır; varsa yerel sinir ağı Türkçe ses (EMA, sonra Piper), yoksa SAPI 5 kullanır.
    pub fn yeni() -> Result<Self, String> {
        Self::yeni_secenekli(None, None, true)
    }

    /// İsteğe bağlı Piper yolu/modeli ile konuşmacıyı başlatır. Elle seçilen Piper EMA'nın önüne geçer.
    /// `piper_kullan: false` SAPI 5'e zorlar.
    pub fn yeni_secenekli(
        piper_exe: Option<&Path>,
        piper_model: Option<&Path>,
        piper_kullan: bool,
    ) -> Result<Self, String> {
        let piper = if piper_kullan { piper_bul(piper_exe, piper_model) } else { None };
        let ema = if piper_kullan && piper_exe.is_none() && piper_model.is_none() { ema::bul() } else { None };
        let (komut_tx, komut_rx) = mpsc::channel::<Komut>();
        let (hazir_tx, hazir_rx) = mpsc::sync_channel::<Result<String, String>>(1);
        let konusuyor = Arc::new(AtomicBool::new(false));
        let k_bayrak = konusuyor.clone();
        let uyandir = komut_tx.clone();

        let is_parcacigi = thread::Builder::new()
            .name("ses-konusmaci".to_string())
            .spawn(move || is_parcacigi_dongusu(ema, piper, k_bayrak, komut_rx, uyandir, hazir_tx))
            .map_err(|e| format!("Ses iş parçacığı başlatılamadı: {e}"))?;

        match hazir_rx.recv() {
            Ok(Ok(ad)) => Ok(Self {
                ad,
                konusuyor,
                gonderici: Mutex::new(Some(komut_tx)),
                is_parcacigi: Some(is_parcacigi),
            }),
            Ok(Err(hata)) => {
                let _ = is_parcacigi.join();
                Err(hata)
            }
            Err(_) => {
                let _ = is_parcacigi.join();
                Err("Ses iş parçacığı başlatma sırasında sonlandı".to_string())
            }
        }
    }

    /// Su anda sesli okuma suruyorsa true doner (surekli dinlemede yankiyi onlemek icin).
    pub fn konusuyor(&self) -> bool {
        self.konusuyor.load(Ordering::SeqCst)
    }

    /// Metni beklemeden seslendirir; önceki konuşmayı kesip yenisini başlatır.
    pub fn soyle(&self, metin: &str) {
        let temiz = metni_temizle(metin);
        if temiz.is_empty() {
            self.komut_gonder(Komut::Sus);
        } else {
            self.komut_gonder(Komut::Soyle(temiz));
        }
    }

    /// Metni, okunmakta olanın ardından seslendirir.
    pub fn ekle(&self, metin: &str) {
        let temiz = metni_temizle(metin);
        if !temiz.is_empty() {
            self.komut_gonder(Komut::Ekle(temiz));
        }
    }

    /// Okunanı da sırada bekleyenleri de keser.
    pub fn sus(&self) {
        self.komut_gonder(Komut::Sus);
    }

    fn komut_gonder(&self, komut: Komut) {
        // Kilit zehirlenmiş olsa bile panik etmez; iş parçacığı ölmüşse sessizce geçer.
        let kilit = match self.gonderici.lock() {
            Ok(k) => k,
            Err(z) => z.into_inner(),
        };
        if let Some(ref tx) = *kilit {
            let _ = tx.send(komut);
        }
    }
}

impl Drop for Konusmaci {
    fn drop(&mut self) {
        // Kapat komutunu ilet ve kanalı bırak ki iş parçacığı beklemeden çıksın.
        let gonderici = match self.gonderici.lock() {
            Ok(mut k) => k.take(),
            Err(z) => z.into_inner().take(),
        };
        if let Some(tx) = gonderici {
            let _ = tx.send(Komut::Kapat);
        }
        if let Some(is_parcacigi) = self.is_parcacigi.take() {
            let _ = is_parcacigi.join();
        }
    }
}

/// Arka plan iş parçacığı: EMA ya da Piper varsa sinir ağı Türkçe sesi kullanır, yoksa SAPI 5'e düşer.
fn is_parcacigi_dongusu(
    ema: Option<PathBuf>,
    piper: Option<PiperAyar>,
    konusuyor: Arc<AtomicBool>,
    komut_rx: mpsc::Receiver<Komut>,
    uyandir: mpsc::Sender<Komut>,
    hazir_tx: mpsc::SyncSender<Result<String, String>>,
) {
    let _com = match ComKoruyucu::baslat() {
        Ok(c) => c,
        Err(e) => {
            let _ = hazir_tx.send(Err(e));
            return;
        }
    };

    let ses: Option<ISpVoice> = unsafe { CoCreateInstance(&SpVoice, None, CLSCTX_ALL) }.ok();
    if let Some(ref s) = ses {
        turkce_ses_sec(s);
    }

    // Model arkada yuklenir; ilk soz gerekirse onu bekler.
    let baslat = || {
        let uyandir = uyandir.clone();
        Ema::baslat(ema.as_deref()?, move || {
            let _ = uyandir.send(Komut::Uyan);
        })
    };
    let ema = baslat();
    let ad = if ema.is_some() {
        "EMA".to_string()
    } else if let Some(ref p) = piper {
        let model_adi = p.model.file_stem().and_then(|s| s.to_str()).unwrap_or("tr");
        format!("Piper ({model_adi})")
    } else if let Some(ref s) = ses {
        secili_ses_adi(s)
    } else {
        let _ = hazir_tx.send(Err("Ses motoru bulunamadı (Piper ve SAPI yok)".into()));
        return;
    };

    if hazir_tx.send(Ok(ad)).is_err() {
        drop(ses);
        return;
    }

    let mut yedek = YedekSes { piper, ses, aktif_wav: None, suren: None };
    dongu(ema, baslat, || Dalga::ac().map(|d| Box::new(d) as Box<dyn Cikis>), &mut yedek, &konusuyor, &komut_rx);
}

/// EMA okuyamayinca konusan ses.
trait Yedek {
    /// false: hicbir ses yok.
    fn seslendir(&mut self, metin: &str) -> bool;
    fn bitti(&mut self) -> bool;
    fn sustur(&mut self);
}

/// Piper, o da yoksa SAPI 5.
struct YedekSes {
    piper: Option<PiperAyar>,
    ses: Option<ISpVoice>,
    aktif_wav: Option<Vec<u8>>,
    /// Okunan cumlenin basladigi ve en gec bitecegi an.
    suren: Option<(Instant, Instant)>,
}

impl Yedek for YedekSes {
    fn seslendir(&mut self, metin: &str) -> bool {
        let bas = Instant::now();
        if let Some(sure) = self.piper.as_ref().and_then(|p| piper_seslendir(p, metin, &mut self.aktif_wav)) {
            self.suren = Some((bas, Instant::now() + sure));
        } else if let Some(ref s) = self.ses {
            // Biten WAV birakilir: yoksa SAPI'nin sustugu gorulmez.
            piper_sustur(&mut self.aktif_wav);
            seslendir(s, metin);
            // Bitisi SAPI bildirir; bu yalniz ses motoru takilirsa gecerli ust sinirdir.
            self.suren = Some((bas, bas + Duration::from_millis(metin.chars().count() as u64 * 200 + 3000)));
        } else {
            return false;
        }
        true
    }

    fn bitti(&mut self) -> bool {
        let Some((bas, son)) = self.suren else { return true };
        let sapi_bitti = || self.aktif_wav.is_none() && bas.elapsed() > SAPI_BASLAMA && self.ses.as_ref().is_some_and(sapi_sustu);
        let bitti = Instant::now() >= son || sapi_bitti();
        if bitti {
            self.suren = None;
        }
        bitti
    }

    fn sustur(&mut self) {
        self.suren = None;
        piper_sustur(&mut self.aktif_wav);
        if let Some(ref s) = self.ses {
            sustur(s);
        }
    }
}

/// EMA'nin okudugu cumle: sesi parca parca gelir.
struct Cumle {
    metin: String,
    parcalar: Vec<Vec<u8>>,
    uretildi: bool,
    /// Sesi eksik kaldi: yedek sesle bastan okunur.
    olmadi: bool,
}

enum Calan {
    Ema(Cumle),
    Yedek,
}

/// EMA'nin cumleleri arasindaki nefes.
const NEFES: Duration = Duration::from_millis(200);
/// Soz bitince cikis bu kadar acik kalir: aygittaki son ses kesilmez, ardindan gelen soz beklemez.
const ACIK_KALMA: Duration = Duration::from_secs(1);

/// Olen ya da takilan EMA en erken bu kadar sonra yeniden baslatilir.
const YENIDEN: Duration = if cfg!(test) { Duration::from_millis(400) } else { Duration::from_secs(60) };

fn vazgec(ema: &mut Option<Ema>) {
    if ema.as_mut().is_some_and(|e| !e.vazgec()) {
        *ema = None;
    }
}

fn dongu(
    mut ema: Option<Ema>,
    baslat: impl Fn() -> Option<Ema>,
    ac: impl Fn() -> Option<Box<dyn Cikis>>,
    yedek: &mut dyn Yedek,
    konusuyor: &AtomicBool,
    komut_rx: &mpsc::Receiver<Komut>,
) {
    let mut kuyruk: VecDeque<String> = VecDeque::new();
    // Ayni anda tek cumle uretilir: sesi bitene dek calan, sonra siradaki.
    let mut siradaki: Option<Cumle> = None;
    let mut calan: Option<Calan> = None;
    let mut cikis: Option<Box<dyn Cikis>> = None;
    // Ara vermeden okunan cumlelerin tamami: yanki buna bakilarak ayiklanir.
    let mut okunan = String::new();
    let mut son_ses = Instant::now();
    let mut nefes = Instant::now();
    // EMA'nin yoklugunun goruldugu ya da yeniden baslatildigi son an.
    let mut oldu: Option<Instant> = None;

    'dis: loop {
        while let Some(e) = ema.as_mut() {
            let d = e.durum();
            if d == Durum::Bekle {
                break;
            }
            if d == Durum::Olu {
                ema = None;
            }
            let c = match calan.as_mut() {
                Some(Calan::Ema(c)) if !c.uretildi => Some(c),
                _ => siradaki.as_mut().filter(|c| !c.uretildi),
            };
            if let Some(c) = c {
                match d {
                    Durum::Parca(p) => c.parcalar.push(p),
                    Durum::Bitti(tamam) => (c.uretildi, c.olmadi) = (true, !tamam),
                    _ => (c.uretildi, c.olmadi) = (true, true),
                }
            }
        }

        let mut yedege = None;
        let bitti = match calan.as_mut() {
            Some(Calan::Ema(c)) => {
                let kalan = cikis.as_mut().and_then(|d| {
                    let caldi = c.parcalar.drain(..).all(|p| {
                        let simdi = Instant::now();
                        let bas = simdi + d.kalan().unwrap_or_default();
                        zarf_ekle(&mut ZARF.lock().unwrap_or_else(|e| e.into_inner()), &p, ema::HIZ, bas, simdi);
                        d.ekle(p)
                    });
                    if caldi && !c.olmadi { d.kalan() } else { None }
                });
                if kalan.is_none() {
                    yedege = Some(c.metin.clone());
                    if !c.uretildi {
                        vazgec(&mut ema);
                    }
                }
                // Parca gecikmisse kuyruk bosalsa da cumle surer.
                let bitti = c.uretildi && kalan == Some(Duration::ZERO);
                if bitti {
                    son_ses = Instant::now();
                    nefes = son_ses + NEFES;
                }
                bitti
            }
            Some(Calan::Yedek) => yedek.bitti(),
            None => false,
        };
        if bitti {
            calan = None;
            if kuyruk.is_empty() && siradaki.is_none() {
                okunan.clear();
                sustu(konusuyor);
            }
        }

        // Siradaki cumlenin sesi, onceki okunurken hazirlanir.
        let uretiliyor = matches!(&calan, Some(Calan::Ema(c)) if !c.uretildi);
        if siradaki.is_none() && !uretiliyor && yedege.is_none() {
            if let Some(metin) = kuyruk.pop_front() {
                // Acilista bir kez gec kalan ses butun oturum boyunca yitirilmesin.
                if ema.is_none() && oldu.get_or_insert_with(Instant::now).elapsed() >= YENIDEN {
                    ema = baslat();
                    oldu = Some(Instant::now());
                }
                // Yeniden yuklenirken soz bekletilmez, yedek ses okur.
                let hazir = oldu.is_none() || ema.as_ref().is_some_and(Ema::hazir);
                if hazir && ema.as_mut().is_some_and(|e| !e.iste(&metin)) {
                    ema = None;
                }
                // Aygit, ses uretilirken acilir.
                if hazir && ema.is_some() && cikis.is_none() {
                    cikis = ac();
                }
                if hazir && cikis.is_none() {
                    vazgec(&mut ema);
                }
                let olmadi = !hazir || ema.is_none() || cikis.is_none();
                siradaki = Some(Cumle { metin, parcalar: Vec::new(), uretildi: olmadi, olmadi });
                if okunan.is_empty() {
                    KULAKLIK.store(kulaklik_mi(), Ordering::SeqCst);
                }
            }
        }

        if calan.is_none() && Instant::now() >= nefes {
            if let Some(c) = siradaki.take_if(|c| c.uretildi || !c.parcalar.is_empty()) {
                if !okunan.is_empty() {
                    okunan.push(' ');
                }
                okunan.push_str(&c.metin);
                soylenen_yaz(&okunan, None);
                konusuyor.store(true, Ordering::SeqCst);
                if c.olmadi || c.parcalar.is_empty() {
                    yedege = Some(c.metin);
                } else {
                    // Onceki cumlede kopan aygit yeniden denenir.
                    if cikis.is_none() {
                        cikis = ac();
                    }
                    calan = Some(Calan::Ema(c));
                    continue;
                }
            }
        }
        if let Some(metin) = yedege {
            cikis = None;
            ZARF.lock().unwrap_or_else(|e| e.into_inner()).clear();
            if yedek.seslendir(&metin) {
                calan = Some(Calan::Yedek);
            } else {
                calan = None;
                if siradaki.take().is_some_and(|c| !c.uretildi) {
                    vazgec(&mut ema);
                }
                kuyruk.clear();
                okunan.clear();
                sustu(konusuyor);
            }
            continue;
        }

        let bosta = calan.is_none() && siradaki.is_none();
        if bosta && cikis.is_some() && son_ses.elapsed() >= ACIK_KALMA {
            cikis = None;
        }
        let ilk = if bosta && cikis.is_none() {
            match komut_rx.recv() {
                Ok(k) => k,
                Err(_) => break,
            }
        } else {
            match komut_rx.recv_timeout(Duration::from_millis(20)) {
                Ok(k) => k,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        };
        let bol = |m: String| if ema.is_some() { ema::cumleler(&m) } else { vec![m] };
        // Birikmis komutlar birlikte uygulanir: yeni soz ve susma, bekleyenleri de siler.
        let mut kes = false;
        for k in std::iter::once(ilk).chain(std::iter::from_fn(|| komut_rx.try_recv().ok())) {
            match k {
                Komut::Kapat => break 'dis,
                Komut::Uyan => {}
                Komut::Ekle(m) => kuyruk.extend(bol(m)),
                Komut::Sus | Komut::Soyle(_) => {
                    kes = true;
                    kuyruk.clear();
                    if let Komut::Soyle(m) = k {
                        kuyruk.extend(bol(m));
                    }
                }
            }
        }
        if kes {
            if let Some(d) = cikis.as_mut() {
                d.kes();
            }
            ZARF.lock().unwrap_or_else(|e| e.into_inner()).clear();
            yedek.sustur();
            let suren = siradaki.take().is_some_and(|c| !c.uretildi) | matches!(calan.take(), Some(Calan::Ema(c)) if !c.uretildi);
            if suren {
                vazgec(&mut ema);
            }
            son_ses = Instant::now();
            nefes = son_ses;
            okunan.clear();
            sustu(konusuyor);
        }
    }

    drop(cikis);
    sustu(konusuyor);
    yedek.sustur();
}

/// Yeni verilen metin hemen baslamaz; bu sureden once "bitti" sayilmaz.
const SAPI_BASLAMA: Duration = Duration::from_millis(120);

fn sapi_sustu(ses: &ISpVoice) -> bool {
    let mut d = SPVOICESTATUS::default();
    unsafe { ses.GetStatus(&mut d, std::ptr::null_mut()) }.is_ok() && d.dwRunningState == SPRS_DONE.0 as u32
}

/// Varsayilan cikis aygiti kulaklik mi? Bilinemezse hoparlor sayilir.
fn kulaklik_mi() -> bool {
    let bicim = || -> windows::core::Result<u32> {
        unsafe {
            let s: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let o = s.GetDefaultAudioEndpoint(eRender, eConsole)?.OpenPropertyStore(STGM_READ)?;
            u32::try_from(&o.GetValue(&PKEY_AudioEndpoint_FormFactor)?)
        }
    };
    bicim().is_ok_and(|b| b == Headphones.0 as u32 || b == Headset.0 as u32)
}

fn sustu(konusuyor: &AtomicBool) {
    konusuyor.store(false, Ordering::SeqCst);
    soylenen_bitti();
}

fn wav_suresi(wav: &[u8]) -> Duration {
    if wav.len() > 44 {
        let byte_rate = u32::from_le_bytes([wav[28], wav[29], wav[30], wav[31]]) as u64;
        if byte_rate > 0 {
            let ms = ((wav.len() - 44) as u64 * 1000) / byte_rate;
            return Duration::from_millis(ms.saturating_add(200));
        }
    }
    Duration::from_secs(2)
}

fn piper_sustur(aktif_wav: &mut Option<Vec<u8>>) {
    if aktif_wav.is_some() {
        unsafe {
            let _ = PlaySoundW(PCWSTR::null(), None, SND_PURGE);
        }
        *aktif_wav = None;
    }
}

/// En uzun metin yavas bilgisayarda da bu surede hazir olur; asan surec takilmistir.
const PIPER_SURE: Duration = Duration::from_secs(60);

/// Surec basariyla bitti mi? Sure dolarsa kapatilir.
fn bitmesini_bekle(cocuk: &mut std::process::Child, sure: Duration) -> bool {
    let bas = Instant::now();
    while bas.elapsed() < sure {
        match cocuk.try_wait() {
            Ok(Some(s)) => return s.success(),
            Ok(None) => thread::sleep(Duration::from_millis(5)),
            Err(_) => break,
        }
    }
    let _ = cocuk.kill();
    let _ = cocuk.wait();
    false
}

fn piper_seslendir(p: &PiperAyar, metin: &str, aktif_wav: &mut Option<Vec<u8>>) -> Option<Duration> {
    let seq = WAV_SAYAC.fetch_add(1, Ordering::Relaxed);
    let yol = std::env::temp_dir().join(format!("ajan_tts_{}_{seq}.wav", std::process::id()));
    let mut cmd = Command::new(&p.exe);
    cmd.arg("-m")
        .arg(&p.model)
        .arg("-f")
        .arg(&yol)
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let mut child = cmd.spawn().ok()?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(metin.as_bytes());
        let _ = stdin.write_all(b"\n");
    }
    let ok = bitmesini_bekle(&mut child, PIPER_SURE);
    let wav = if ok { std::fs::read(&yol).ok() } else { None };
    let _ = std::fs::remove_file(&yol);
    let wav = wav.filter(|b| b.len() > 44)?;
    wav_cal(wav, aktif_wav)
}

fn wav_cal(wav: Vec<u8>, aktif_wav: &mut Option<Vec<u8>>) -> Option<Duration> {
    // Onceki ses birakilmadan once calmayi kesmeli: tampon onun.
    piper_sustur(aktif_wav);
    let sure = wav_suresi(&wav);
    let buf = aktif_wav.insert(wav);
    let ptr = PCWSTR(buf.as_ptr() as *const u16);
    if unsafe { PlaySoundW(ptr, None, SND_MEMORY | SND_ASYNC | SND_NODEFAULT) }.as_bool() {
        return Some(sure);
    }
    *aktif_wav = None;
    None
}

fn secili_ses_adi(ses: &ISpVoice) -> String {
    unsafe {
        let Ok(token) = ses.GetVoice() else { return String::new() };
        token.GetStringValue(PCWSTR::null()).map_or(String::new(), |p| {
            let s = p.to_string().unwrap_or_default();
            windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as _));
            s
        })
    }
}

/// Önce OneCore, sonra standart SAPI kategorisinde Türkçe ses arar.
fn turkce_ses_sec(ses: &ISpVoice) {
    for kategori_id in [ONECORE_SES_KATEGORISI, SPCAT_VOICES] {
        for suzgec in TURKCE_DIL_OZNITELIKLERI {
            if kategoride_turkce_sec(ses, kategori_id, suzgec) {
                return;
            }
        }
    }
}

/// Verilen SAPI kategorisinde `Language=41F` öznitelikli ilk geçerli sesi seçer.
fn kategoride_turkce_sec(ses: &ISpVoice, kategori_id: PCWSTR, suzgec: PCWSTR) -> bool {
    unsafe {
        let kategori: ISpObjectTokenCategory =
            match CoCreateInstance(&SpObjectTokenCategory, None, CLSCTX_ALL) {
                Ok(k) => k,
                Err(_) => return false,
            };

        // windows 0.58: SetId(PCWSTR, BOOL) -> Result<()>; FALSE ile eksik anahtar oluşturulmaz.
        if !kategori.SetId(kategori_id, FALSE).is_ok() {
            return false;
        }

        // windows 0.58: EnumTokens(PCWSTR, PCWSTR) -> Result<IEnumSpObjectTokens>
        let sayac: IEnumSpObjectTokens =
            match kategori.EnumTokens(suzgec, PCWSTR::null()) {
                Ok(s) => s,
                Err(_) => return false,
            };

        loop {
            let mut token: Option<ISpObjectToken> = None;
            let mut alinan: u32 = 0;

            // windows 0.58: Next(celt, *mut Option<ISpObjectToken>, Option<*mut u32>)
            // S_FALSE (0 öğe) durumunda da is_ok() true dönebileceğinden alinan == 0 denetlenir.
            if !sayac.Next(1, &mut token, Some(&mut alinan)).is_ok() || alinan == 0 {
                return false;
            }

            if let Some(secilen) = token {
                // windows 0.58: SetVoice(&ISpObjectToken) -> Result<()>
                if ses.SetVoice(&secilen).is_ok() {
                    return true;
                }
            }
        }
    }
}

fn seslendir(ses: &ISpVoice, temiz_metin: &str) {
    let genis: Vec<u16> = temiz_metin
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    // windows 0.58: Speak(PCWSTR, u32, Option<*mut u32>) -> Result<()>
    let _ = unsafe { ses.Speak(PCWSTR::from_raw(genis.as_ptr()), KONUSMA_BAYRAKLARI, None) };
}

fn sustur(ses: &ISpVoice) {
    // NULL metin + SPF_PURGEBEFORESPEAK aktif konuşmayı anında keser; SPF_ASYNC bloklamaz.
    let _ = unsafe { ses.Speak(PCWSTR::null(), SUSMA_BAYRAKLARI, None) };
}

#[cfg(test)]
mod testler {
    use super::*;
    use crate::ema::testler::{parca, sahte};
    use std::sync::MutexGuard;

    #[derive(Default)]
    struct Kayit {
        /// Aygita verilen parcalarin ilk baytlari ve verildikleri an.
        calinan: Vec<(u8, Instant)>,
        bitis: Option<Instant>,
        kesildi: Option<Instant>,
        yedek: Vec<String>,
        acilan: usize,
        aygit_yok: bool,
        /// Bu kadar parcadan sonra aygit kopar.
        kopar: Option<usize>,
    }

    type Ortak = Arc<Mutex<Kayit>>;

    struct SahteCikis(Ortak);

    impl Cikis for SahteCikis {
        fn ekle(&mut self, ses: Vec<u8>) -> bool {
            let mut k = self.0.lock().unwrap();
            let simdi = Instant::now();
            k.calinan.push((ses[0], simdi));
            let bas = k.bitis.map_or(simdi, |b| b.max(simdi));
            k.bitis = Some(bas + Duration::from_micros(ses.len() as u64 * 1_000_000 / ema::BAYT_SN as u64));
            true
        }
        fn kalan(&mut self) -> Option<Duration> {
            let k = self.0.lock().unwrap();
            if k.kopar.is_some_and(|n| k.calinan.len() >= n) {
                return None;
            }
            Some(k.bitis.map_or(Duration::ZERO, |b| b.saturating_duration_since(Instant::now())))
        }
        fn kes(&mut self) {
            let mut k = self.0.lock().unwrap();
            (k.bitis, k.kesildi) = (None, Some(Instant::now()));
        }
    }

    struct SahteYedek(Ortak, Instant);

    impl Yedek for SahteYedek {
        fn seslendir(&mut self, metin: &str) -> bool {
            self.0.lock().unwrap().yedek.push(metin.into());
            self.1 = Instant::now() + Duration::from_millis(80);
            true
        }
        fn bitti(&mut self) -> bool {
            Instant::now() >= self.1
        }
        fn sustur(&mut self) {
            self.1 = Instant::now();
        }
    }

    struct Duzen {
        k: Konusmaci,
        kayit: Ortak,
        /// `SOYLENEN` ortak: bu testler sirayla kosar.
        _sira: MutexGuard<'static, ()>,
    }

    /// Her cumle, bas harfiyle dolu `n` adet 100 ms'lik parca olarak, aralarinda 30 ms ile "uretilir".
    /// 'x' ile baslayan cumlede surec ilk parcadan sonra olur, 'o' ile baslayan okunamaz.
    fn kur(n: usize, kayit: Kayit) -> Duzen {
        let _sira = SIRA.lock().unwrap_or_else(|e| e.into_inner());
        let kayit = Arc::new(Mutex::new(kayit));
        let (tx, rx) = mpsc::channel();
        let konusuyor = Arc::new(AtomicBool::new(false));
        let (ortak, bayrak, uyandir) = (kayit.clone(), konusuyor.clone(), tx.clone());
        let is_parcacigi = thread::spawn(move || {
            let uretim = move |no, m: &str, cik: &mut dyn Write| {
                let harf = m.bytes().next().unwrap_or(0);
                for i in 0..if harf == 0 || harf == b'o' { 0 } else { n } {
                    if i > 0 {
                        thread::sleep(Duration::from_millis(30));
                    }
                    let _ = cik.write_all(&parca(no, &[harf; ema::BAYT_SN as usize / 10]));
                    assert_ne!(harf, b'x', "sahte surec oldu");
                }
                let _ = cik.write_all(&parca(no, b""));
            };
            let baslat = || {
                let uyandir = uyandir.clone();
                Some(sahte(uretim, move || {
                    let _ = uyandir.send(Komut::Uyan);
                }))
            };
            let o = ortak.clone();
            let ac = move || {
                o.lock().unwrap().acilan += 1;
                (!o.lock().unwrap().aygit_yok).then(|| Box::new(SahteCikis(o.clone())) as Box<dyn Cikis>)
            };
            dongu(baslat(), baslat, ac, &mut SahteYedek(ortak, Instant::now()), &bayrak, &rx);
        });
        let k = Konusmaci { ad: "sahte".into(), konusuyor, gonderici: Mutex::new(Some(tx)), is_parcacigi: Some(is_parcacigi) };
        Duzen { k, kayit, _sira }
    }

    impl Duzen {
        fn bekle(&self, kosul: impl Fn(&Self) -> bool) -> Duration {
            let b = Instant::now();
            while !kosul(self) {
                assert!(b.elapsed() < Duration::from_secs(5), "beklenen olmadi: {:?}", self.harfler());
                thread::sleep(Duration::from_millis(1));
            }
            b.elapsed()
        }
        fn harfler(&self) -> String {
            self.kayit.lock().unwrap().calinan.iter().map(|(h, _)| *h as char).collect()
        }
        fn yedek(&self) -> Vec<String> {
            self.kayit.lock().unwrap().yedek.clone()
        }
        fn konus_ve_bekle(&self) {
            self.bekle(|d| d.k.konusuyor());
            self.bekle(|d| !d.k.konusuyor());
        }
    }

    #[test]
    fn takilan_surec_kapatilir() {
        let ac = |k: &str| {
            Command::new("cmd").args(["/c", k]).creation_flags(CREATE_NO_WINDOW).stdin(Stdio::piped()).stdout(Stdio::null()).spawn().unwrap()
        };
        assert!(bitmesini_bekle(&mut ac("exit 0"), Duration::from_secs(20)));
        assert!(!bitmesini_bekle(&mut ac("exit 3"), Duration::from_secs(20)));
        // Girdisi acik kaldikca bitmez.
        let (mut c, bas) = (ac("set /p x="), Instant::now());
        let _gir = c.stdin.take();
        assert!(!bitmesini_bekle(&mut c, Duration::from_millis(300)));
        assert!(bas.elapsed() < Duration::from_secs(10) && c.try_wait().unwrap().is_some());
    }

    #[test]
    fn agiz_calinan_sesin_duzeyini_izler() {
        let ms = Duration::from_millis;
        let bayt = |v: i16, sure: usize| v.to_le_bytes().repeat(48 * sure);
        let simdi = Instant::now();
        let bas = simdi + ms(60);
        let mut z = Zarf::new();
        zarf_ekle(&mut z, &[bayt(0, 200), bayt(6000, 400)].concat(), 48_000, bas, simdi);
        assert_eq!(z.len(), 15);
        assert_eq!(zarf_duzeyi(&mut z, simdi), 0.0, "henuz duyulmadi");
        assert_eq!(zarf_duzeyi(&mut z, bas + ms(150)), 0.0);
        assert!(zarf_duzeyi(&mut z, bas + ms(300)) > 0.5);
        // Sonraki parca oncekinin ardina eklenir, calinmislar birikmez.
        zarf_ekle(&mut z, &bayt(300, 80), 48_000, bas + ms(600), bas + ms(560));
        assert!(z.len() <= 4);
        assert!(zarf_duzeyi(&mut z, bas + ms(610)) < 0.1);
        assert_eq!(zarf_duzeyi(&mut z, bas + ms(900)), 0.12);
        // Bozuk ya da bos parca.
        zarf_ekle(&mut z, &[], 48_000, simdi, simdi);
        zarf_ekle(&mut z, &[1], 0, simdi, simdi);
    }
    #[test]
    fn ilk_parca_uretim_bitmeden_calinir() {
        let d = kur(4, Kayit::default());
        d.k.ekle("abc");
        d.bekle(|d| d.k.konusuyor());
        assert!(d.harfler().len() < 4);
        assert_eq!(soylenen(Duration::ZERO).unwrap().metin, "abc");
        d.bekle(|d| !d.k.konusuyor());
        assert_eq!(d.harfler(), "aaaa");
        let k = d.kayit.lock().unwrap();
        // Dort parca aralik vermeden 400 ms surer; soz ondan once bitmis sayilmaz.
        assert!(k.calinan[0].1.elapsed() >= Duration::from_millis(400));
        assert!(k.bitis.unwrap() - k.calinan[0].1 < Duration::from_millis(480));
        assert!(k.yedek.is_empty());
    }

    #[test]
    fn sus_aninda_keser_ve_eski_ses_geri_gelmez() {
        let d = kur(20, Kayit::default());
        d.k.ekle("abc");
        d.bekle(|d| d.harfler().len() >= 2);
        let t = Instant::now();
        d.k.sus();
        d.bekle(|d| !d.k.konusuyor());
        let kesildi = d.kayit.lock().unwrap().kesildi.unwrap();
        assert!(kesildi - t <= Duration::from_millis(50), "{:?}", kesildi - t);
        let n = d.harfler().len();
        thread::sleep(Duration::from_millis(150));
        assert_eq!(d.harfler().len(), n);
        assert!(!d.k.konusuyor());
        assert_eq!(soylenen(Duration::ZERO), None);
        d.k.soyle("yeni");
        d.konus_ve_bekle();
        assert!(d.harfler()[n..].bytes().all(|h| h == b'y'));
        assert_eq!(d.harfler().len(), n + 20);
    }

    #[test]
    fn yeni_soz_oncekini_ve_sirayi_siler() {
        let d = kur(3, Kayit::default());
        d.k.ekle("abc");
        d.k.ekle("bcd");
        d.bekle(|d| d.k.konusuyor());
        d.k.soyle("yeni");
        d.bekle(|d| d.harfler().ends_with("yyy"));
        d.bekle(|d| !d.k.konusuyor());
        assert!(!d.harfler().contains('b'));
        assert_eq!(soylenen(Duration::from_secs(5)).unwrap().metin, "yeni");
    }

    #[test]
    fn sonraki_cumle_sirasi_gelince_soylenen_sayilir() {
        let d = kur(2, Kayit::default());
        d.k.ekle("abc");
        d.k.ekle("bcd");
        d.bekle(|d| d.k.konusuyor());
        thread::sleep(Duration::from_millis(120));
        assert_eq!(soylenen(Duration::ZERO).unwrap().metin, "abc");
        d.bekle(|d| d.harfler() == "aabb");
        assert!(d.k.konusuyor());
        assert_eq!(soylenen(Duration::ZERO).unwrap().metin, "abc bcd");
        d.bekle(|d| !d.k.konusuyor());
        let k = d.kayit.lock().unwrap();
        // Ikinci cumle hazirdi; arada yalniz nefes payi var. Aygit bir kez acildi.
        let ara = k.calinan[2].1 - k.calinan[0].1 - Duration::from_millis(200);
        assert!(ara >= NEFES && ara < NEFES + Duration::from_millis(100), "{ara:?}");
        assert_eq!(k.acilan, 1);
    }

    #[test]
    fn aygit_acilamazsa_yedek_ses_okur() {
        let d = kur(2, Kayit { aygit_yok: true, ..Default::default() });
        d.k.ekle("abc");
        d.konus_ve_bekle();
        assert_eq!((d.harfler(), d.yedek()), (String::new(), vec!["abc".to_string()]));
        // Aygit geri gelince EMA yine konusur.
        d.kayit.lock().unwrap().aygit_yok = false;
        d.k.ekle("bcd");
        d.konus_ve_bekle();
        assert_eq!((d.harfler().as_str(), d.yedek().len()), ("bb", 1));
    }

    #[test]
    fn cikarilan_aygitta_cumle_yedek_sesle_okunur() {
        let d = kur(5, Kayit { kopar: Some(2), ..Default::default() });
        d.k.ekle("abc");
        d.bekle(|d| !d.yedek().is_empty());
        assert!(d.k.konusuyor());
        d.kayit.lock().unwrap().kopar = None;
        d.k.ekle("bcd");
        d.bekle(|d| d.harfler().ends_with("bbbbb"));
        d.bekle(|d| !d.k.konusuyor());
        assert_eq!((d.harfler().as_str(), d.yedek()), ("aabbbbb", vec!["abc".to_string()]));
    }

    #[test]
    fn olen_ya_da_okuyamayan_emada_yedege_gecilir() {
        let d = kur(3, Kayit::default());
        d.k.ekle("okunamaz");
        d.k.ekle("abc");
        d.bekle(|d| d.harfler() == "aaa");
        d.bekle(|d| !d.k.konusuyor());
        assert_eq!(d.yedek(), ["okunamaz"]);
        d.k.ekle("xyz");
        d.k.ekle("son");
        d.bekle(|d| d.yedek().len() == 3);
        d.bekle(|d| !d.k.konusuyor());
        assert_eq!(d.yedek(), ["okunamaz", "xyz", "son"]);
        // Olmeden once gelen parca calinmis olabilir.
        assert_eq!(d.harfler().trim_end_matches('x'), "aaa");
    }

    #[test]
    fn olen_ema_sonra_yeniden_baslar_yuklenirken_yedek_okur() {
        let d = kur(1, Kayit::default());
        d.k.ekle("xyz");
        d.konus_ve_bekle();
        // Hemen yeniden denenmez.
        d.k.ekle("abc");
        d.konus_ve_bekle();
        thread::sleep(YENIDEN);
        // Bu soz yeni sureci baslatir ama onu beklemez.
        d.k.ekle("bcd");
        d.konus_ve_bekle();
        assert_eq!(d.yedek(), ["xyz", "abc", "bcd"]);
        d.k.ekle("cde");
        d.konus_ve_bekle();
        assert_eq!((d.yedek().len(), d.harfler().ends_with('c')), (3, true));
    }

    #[test]
    fn soz_bitince_aygit_birakilir_kapanis_beklemez() {
        let d = kur(1, Kayit::default());
        d.k.ekle("abc");
        d.konus_ve_bekle();
        // Hemen gelen soz ayni hatti kullanir; bosta birakilan hat yeniden acilir.
        d.k.ekle("bcd");
        d.konus_ve_bekle();
        assert_eq!(d.kayit.lock().unwrap().acilan, 1);
        thread::sleep(ACIK_KALMA + Duration::from_millis(100));
        assert_eq!(Arc::strong_count(&d.kayit), 3);
        d.k.ekle("cde");
        d.bekle(|d| d.k.konusuyor());
        assert_eq!(d.kayit.lock().unwrap().acilan, 2);
        let t = Instant::now();
        drop(d.k);
        assert!(t.elapsed() < Duration::from_millis(100));
    }
}
}
#[cfg(windows)]
pub use win_impl::Konusmaci;

#[cfg(not(windows))]
pub struct Konusmaci {
    pub ad: String,
    #[allow(dead_code)]
    konusuyor: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

#[cfg(not(windows))]
impl Konusmaci {
    pub fn yeni() -> Result<Self, String> {
        Self::yeni_secenekli(None, None, false)
    }

    pub fn yeni_secenekli(
        _piper_exe: Option<&Path>,
        _piper_model: Option<&Path>,
        _piper_kullan: bool,
    ) -> Result<Self, String> {
        Ok(Self {
            ad: if cfg!(target_os = "macos") { "macOS say".into() } else { "sessiz".into() },
            konusuyor: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
        })
    }

    pub fn konusuyor(&self) -> bool {
        self.konusuyor.load(std::sync::atomic::Ordering::SeqCst)
    }

    pub fn soyle(&self, metin: &str) {
        let temiz = metni_temizle(metin);
        if temiz.is_empty() {
            return;
        }
        #[cfg(target_os = "macos")]
        {
            let sure = Duration::from_millis(temiz.chars().count() as u64 * 75 + 400);
            soylenen_yaz(&temiz, Some(Instant::now() + sure));
            let _ = std::process::Command::new("say").arg(&temiz).spawn();
        }
    }

    pub fn ekle(&self, metin: &str) {
        self.soyle(metin);
    }

    pub fn sus(&self) {}
}

/// Metinden NUL (`'\0'`) karakterlerini atar ve en fazla 2000 Unicode karakterle sınırlar.
fn metni_temizle(metin: &str) -> String {
    metin
        .chars()
        .filter(|&c| c != '\0')
        .take(AZAMI_KARAKTER)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // Konusmaci'nin Send + Sync olduğunu derleme zamanında doğrular.
    const _: fn() = || {
        fn kontrol<T: Send + Sync>() {}
        kontrol::<Konusmaci>();
    };

    #[test]
    fn soylenen_metin_bitince_kisa_sure_hatirlanir() {
        let _sira = SIRA.lock().unwrap_or_else(|e| e.into_inner());
        let m = |pay| soylenen(pay).map(|s| (s.metin, s.gecen.is_some()));
        soylenen_yaz("Bitti efendim", None);
        assert_eq!(m(Duration::ZERO), Some(("Bitti efendim".into(), false)));
        soylenen_bitti();
        assert_eq!(m(Duration::from_secs(60)), Some(("Bitti efendim".into(), true)));
        assert_eq!(soylenen(Duration::ZERO), None);
    }

    #[test]
    fn normal_turkce_metin_korunur() {
        let metin = "Merhaba <voice> ğüşiöçİĞÜŞÖÇ 123";
        assert_eq!(metni_temizle(metin), metin);
    }

    #[test]
    fn nul_karakterleri_atilir() {
        let metin = "\0mer\0ha\0ba\0";
        assert_eq!(metni_temizle(metin), "merhaba");
        assert_eq!(metni_temizle("\0\0\0"), "");
    }

    #[test]
    fn ikibin_karakterden_uzun_metin_kesilir() {
        let uzun = "ş".repeat(2500);
        let temiz = metni_temizle(&uzun);
        assert_eq!(temiz.chars().count(), AZAMI_KARAKTER);
        assert!(temiz.chars().all(|c| c == 'ş'));
    }

    #[test]
    fn nul_atma_ve_kesme_birlikte_calisir() {
        let mut karisik = String::new();
        for _ in 0..2100 {
            karisik.push('\0');
            karisik.push('ğ');
        }
        let temiz = metni_temizle(&karisik);
        assert_eq!(temiz.chars().count(), AZAMI_KARAKTER);
        assert!(!temiz.contains('\0'));
    }

    #[test]
    #[ignore = "Gerçek Windows ses çıkışı üretir; elle çalıştırın"]
    fn canli_turkce_ses_denemesi() {
        let konusmaci = Konusmaci::yeni().expect("Konusmaci başlatılamadı");
        konusmaci.soyle("Merhaba, bu bir Türkçe SAPI beş ses denemesidir.");
        std::thread::sleep(std::time::Duration::from_secs(2));
        konusmaci.sus();
    }
}

#[cfg(all(test, windows))]
mod ad_testi {
    /// Piper ya da Tolga secilmeli.
    #[test]
    fn turkce_ses_secilir() {
        let k = super::Konusmaci::yeni().unwrap();
        println!("SECILEN SES: {}", k.ad);
        if k.ad == "EMA" {
            assert!(crate::ema::bul().is_some());
        } else if super::piper_bul(None, None).is_some() {
            assert!(k.ad.starts_with("Piper"), "{}", k.ad);
        } else {
            let kurulu = std::process::Command::new("reg")
                .args(["query", r"HKLM\SOFTWARE\Microsoft\Speech_OneCore\Voices\Tokens\MSTTS_V110_trTR_Tolga"])
                .output()
                .is_ok_and(|o| o.status.success());
            if kurulu {
                assert!(k.ad.contains("Tolga"), "{}", k.ad);
            }
        }
    }

    /// Gercek ses cikarir: ilk soz, araya girme ve EMA olunce yedek sese donus.
    #[test]
    #[ignore = "EMA kurulumu ister ve ses cikarir; elle calistirin"]
    fn canli_ema_konusmaci() {
        use std::time::{Duration, Instant};
        let bekle = |k: &super::Konusmaci, on: bool| {
            let b = Instant::now();
            while k.konusuyor() != on && b.elapsed() < Duration::from_secs(30) {
                std::thread::sleep(Duration::from_millis(2));
            }
            b.elapsed().as_millis()
        };
        let k = super::Konusmaci::yeni().unwrap();
        assert_eq!(k.ad, "EMA");
        k.ekle("Merhaba, ben Ajan.");
        println!("yukleme dahil ilk ses: {} ms", bekle(&k, true));
        println!("okuma: {} ms", bekle(&k, false));
        k.ekle("YouTube'da Taylor Swift'in son klibini açtım, iyi seyirler.");
        k.ekle("İstersen sesini de kısarım.");
        println!("sicak ilk ses: {} ms", bekle(&k, true));
        println!("iki cumle: {} ms", bekle(&k, false));
        k.ekle("Bu cümle yarıda kesilecek, çünkü kullanıcı araya girdi ve konuşmaya başladı.");
        bekle(&k, true);
        std::thread::sleep(Duration::from_millis(700));
        k.sus();
        let ms = bekle(&k, false);
        println!("susma: {ms} ms");
        assert!(ms < 300);
        // Uretilirken kesilen soz sonradan okunmaz.
        k.ekle("Bu hiç duyulmamalı, çünkü hemen vazgeçildi.");
        std::thread::sleep(Duration::from_millis(60));
        k.sus();
        std::thread::sleep(Duration::from_millis(1200));
        assert!(!k.konusuyor());
        k.soyle("Tamam.");
        println!("vazgecme sonrasi: {} ms", bekle(&k, true));
        bekle(&k, false);
        // EMA'nin okuyamadigi metin yedek sesle okunur ve bitisi gorulur.
        k.ekle("Привет, как дела сегодня, друзья мои?");
        bekle(&k, true);
        let ms = bekle(&k, false);
        println!("yedek ses: {ms} ms");
        assert!(ms < 7000, "{ms}");
    }

    #[test]
    fn sapi_zorlanabilir() {
        let k = super::Konusmaci::yeni_secenekli(None, None, false).unwrap();
        assert!(!k.ad.starts_with("Piper"), "{}", k.ad);
    }
}

