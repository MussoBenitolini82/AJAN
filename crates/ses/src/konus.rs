//! Türkçe metin seslendirme modülü (Windows SAPI 5 / Piper, macOS `say`).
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

/// Su anda ya da en cok `pay` once seslendirilen metin: mikrofon onu kullanicinin sozu sanmasin.
pub fn soylenen(pay: Duration) -> Option<String> {
    let s = SOYLENEN.lock().unwrap_or_else(|e| e.into_inner());
    s.as_ref().filter(|(_, bitis)| bitis.is_none_or(|b| Instant::now() < b + pay)).map(|(m, _)| m.clone())
}

#[cfg_attr(not(any(windows, target_os = "macos", test)), allow(dead_code))]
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

/// Mevcut konuşmayı anında kesme bayrakları.
#[cfg(windows)]
const SUSMA_BAYRAKLARI: u32 = (SPF_ASYNC.0 as u32) | (SPF_PURGEBEFORESPEAK.0 as u32);

#[cfg(windows)]
mod win_impl {
    use super::*;
enum Komut {
    Soyle(String),
    Sus,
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
    /// Kendi iş parçacığını başlatır; varsa yerel sinir ağı Türkçe ses (Piper), yoksa SAPI 5 kullanır.
    pub fn yeni() -> Result<Self, String> {
        Self::yeni_secenekli(None, None, true)
    }

    /// İsteğe bağlı Piper yolu/modeli ile konuşmacıyı başlatır. `piper_kullan: false` SAPI 5'e zorlar.
    pub fn yeni_secenekli(
        piper_exe: Option<&Path>,
        piper_model: Option<&Path>,
        piper_kullan: bool,
    ) -> Result<Self, String> {
        let piper = if piper_kullan { piper_bul(piper_exe, piper_model) } else { None };
        let (komut_tx, komut_rx) = mpsc::channel::<Komut>();
        let (hazir_tx, hazir_rx) = mpsc::sync_channel::<Result<String, String>>(1);
        let konusuyor = Arc::new(AtomicBool::new(false));
        let k_bayrak = konusuyor.clone();

        let is_parcacigi = thread::Builder::new()
            .name("ses-konusmaci".to_string())
            .spawn(move || is_parcacigi_dongusu(piper, k_bayrak, komut_rx, hazir_tx))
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

    /// O an okunmakta olan konuşmayı keser.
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

/// Arka plan iş parçacığı: Piper varsa sinir ağı Türkçe sesi kullanır, yoksa SAPI 5'e düşer.
fn is_parcacigi_dongusu(
    piper: Option<PiperAyar>,
    konusuyor: Arc<AtomicBool>,
    komut_rx: mpsc::Receiver<Komut>,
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

    let ad = if let Some(ref p) = piper {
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

    let mut aktif_wav: Option<Vec<u8>> = None;
    let mut bitis: Option<Instant> = None;

    loop {
        let ilk_komut = if let Some(son) = bitis {
            let kalan = son.saturating_duration_since(Instant::now());
            if kalan.is_zero() {
                bitis = None;
                sustu(&konusuyor);
                continue;
            }
            match komut_rx.recv_timeout(kalan.min(Duration::from_millis(50))) {
                Ok(k) => k,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        } else {
            match komut_rx.recv() {
                Ok(k) => k,
                Err(_) => break,
            }
        };

        // Hızlı ardışık çağrılarda kuyruğu erit: Kapat önceliklidir,
        // aksi halde yalnızca en son Soyle/Sus isteği uygulanır.
        let mut son_komut = ilk_komut;
        if !matches!(son_komut, Komut::Kapat) {
            while let Ok(siradaki) = komut_rx.try_recv() {
                son_komut = siradaki;
                if matches!(son_komut, Komut::Kapat) {
                    break;
                }
            }
        }

        match son_komut {
            Komut::Soyle(metin) => {
                piper_sustur(&mut aktif_wav);
                if let Some(ref s) = ses {
                    sustur(s);
                }
                soylenen_yaz(&metin, None);
                konusuyor.store(true, Ordering::SeqCst);
                if let Some(sure) = piper.as_ref().and_then(|p| piper_seslendir(p, &metin, &mut aktif_wav)) {
                    bitis = Some(Instant::now() + sure);
                } else if let Some(ref s) = ses {
                    seslendir(s, &metin);
                    // SAPI icin yaklasik sure (saniyede ~14 karakter + 400 ms pay).
                    let ms = (metin.chars().count() as u64 * 75).clamp(400, 20_000) + 400;
                    bitis = Some(Instant::now() + Duration::from_millis(ms));
                } else {
                    sustu(&konusuyor);
                    bitis = None;
                }
            }
            Komut::Sus => {
                piper_sustur(&mut aktif_wav);
                if let Some(ref s) = ses {
                    sustur(s);
                }
                sustu(&konusuyor);
                bitis = None;
            }
            Komut::Kapat => break,
        }
    }

    sustu(&konusuyor);
    piper_sustur(&mut aktif_wav);
    if let Some(ref s) = ses {
        sustur(s);
    }
    drop(ses);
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
    let ok = child.wait().is_ok_and(|s| s.success());
    let wav = if ok { std::fs::read(&yol).ok() } else { None };
    let _ = std::fs::remove_file(&yol);
    let wav = wav.filter(|b| b.len() > 44)?;
    let sure = wav_suresi(&wav);
    *aktif_wav = Some(wav);
    if let Some(ref buf) = *aktif_wav {
        let ptr = PCWSTR(buf.as_ptr() as *const u16);
        let bayrak = SND_MEMORY | SND_ASYNC | SND_NODEFAULT;
        if unsafe { PlaySoundW(ptr, None, bayrak) }.as_bool() {
            return Some(sure);
        }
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
        soylenen_yaz("Bitti efendim", None);
        assert_eq!(soylenen(Duration::ZERO).as_deref(), Some("Bitti efendim"));
        soylenen_bitti();
        assert_eq!(soylenen(Duration::from_secs(60)).as_deref(), Some("Bitti efendim"));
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
        if super::piper_bul(None, None).is_some() {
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

    #[test]
    fn sapi_zorlanabilir() {
        let k = super::Konusmaci::yeni_secenekli(None, None, false).unwrap();
        assert!(!k.ad.starts_with("Piper"), "{}", k.ad);
    }
}

