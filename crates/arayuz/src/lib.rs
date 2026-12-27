//! Masaustu arayuzu: onay karti, komut cubugu, tepsi simgesi ve tiklamalari geciren gosterim.
//! Windows'ta Win32 + WebView2 Acrylic; macOS/Unix'te yerel bildirim + onay penceresi + komut dongusu.

#[cfg(all(windows, test))]
mod canli;
pub mod cipler;
#[cfg(windows)]
mod cizim;
#[cfg(windows)]
mod cubuk;
#[cfg(windows)]
mod dosya;
#[cfg(windows)]
mod gecmis;
#[cfg(windows)]
mod kart;
#[cfg(windows)]
mod katman;
#[cfg(windows)]
mod ada;
#[cfg(windows)]
mod surat;
#[cfg(windows)]
mod sag;
#[cfg(windows)]
mod kenar;
#[cfg(windows)]
mod kisayol;
#[cfg(windows)]
mod metin;
#[cfg(windows)]
mod onay;
#[cfg(windows)]
mod pencere;
#[cfg(windows)]
mod tepsi;
#[cfg(windows)]
mod yerlesim;

#[cfg(not(windows))]
mod unix;
#[cfg(not(windows))]
pub use unix::Ui;

use giris::PhysicalLog;
use ortak::{Element, GuardState, Mode, Rect, StopToken};
use std::path::PathBuf;
use std::time::Duration;

#[cfg(windows)]
use onay::Slot;
#[cfg(windows)]
use ortak::{Confirm, ConfirmRequest, Error, Result};
#[cfg(windows)]
use pencere::{App, Cmd};
#[cfg(windows)]
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(windows)]
use std::sync::{mpsc, Arc, Mutex};
#[cfg(windows)]
use std::thread::{JoinHandle, ThreadId};
#[cfg(windows)]
use std::time::Instant;
#[cfg(windows)]
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
#[cfg(windows)]
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

#[cfg(windows)]
pub(crate) fn os_err(what: &str, e: windows::core::Error) -> Error {
    Error::Os(format!("{what}: {e}"))
}
#[cfg(windows)]
pub(crate) fn last_err(what: &str) -> Error {
    os_err(what, windows::core::Error::from_win32())
}

/// Durdurma ve onay iptali bu aralikla yoklanir.
#[cfg(windows)]
const POLL: Duration = Duration::from_millis(25);
/// Gizlenen pencerenin ekrandan silinmesi: iki kare.
#[cfg(windows)]
const HIDE_WAIT: Duration = Duration::from_millis(35);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UiEvent {
    Command(String),
    /// Arayuz `StopToken::stop`u cagirdiktan sonra gelir.
    Stop,
    /// Yalniz fiziksel girdiyle. `resume_by_user` cagrisi dinleyene aittir.
    ResumeByUser,
    MicToggle,
    /// Mikrofon dugmesine basildi (basili tutup konusma veya tek tik baslangici). Ardindan hep tek bir
    /// `MicTap` ya da `MicHoldEnd` gelir.
    MicHoldStart,
    /// Basis kisa surdu: dinleme surer, konusma bitince kendiliginden biter.
    MicTap,
    /// Baslayan dinlemeden vazgecildi: soylenen atilir.
    MicVazgec,
    /// Mikrofon dugmesi basili tutulduktan sonra birakildi; kaydi hemen bitirip yaziya cevirir.
    MicHoldEnd,
    /// Tepsi menusunden surekli dinleme (sohbet modu) ac/kapa.
    ChatModeToggle,
    Quit,
    /// Yukseltme yalniz fiziksel girdiyle gelir; kabul edilince `Ui::set_mode` cagrilir.
    ModeRequest(Mode),
    OpenSettings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Status {
    #[default]
    Ready,
    Working,
    Paused,
    Stopped,
    Listening,
}
impl Status {
    #[allow(dead_code)]
    pub(crate) fn label(self) -> &'static str {
        match self {
            Status::Ready => "Hazır",
            Status::Working => "Çalışıyor",
            Status::Paused => "Duraklatıldı",
            Status::Stopped => "Durduruldu",
            Status::Listening => "Dinliyorum",
        }
    }
    /// Nobetin durumu uygulamanin soyledigini ezer.
    #[allow(dead_code)]
    pub(crate) fn seen(self, guard: GuardState) -> Status {
        match (guard, self) {
            (GuardState::Stopped, _) => Status::Stopped,
            (GuardState::Paused, _) => Status::Paused,
            (GuardState::Ready, Status::Stopped) => Status::Ready,
            (GuardState::Ready, s) => s,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tone {
    #[default]
    Accent,
    Ok,
    Warn,
    Stop,
}
#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    Box { rect: Rect, tone: Tone },
    Circle { x: i32, y: i32, r: i32, tone: Tone },
    Arrow { from: (i32, i32), to: (i32, i32), tone: Tone },
    Label { x: i32, y: i32, text: String, tone: Tone },
}
/// `show_target` hedefi.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    Rect(Rect),
    Point(i32, i32),
    /// Suren adim: `Hide` gelene dek kalir. Yeri yoksa etiket birincil ekranin ustunde durur.
    Step(Option<Rect>),
    /// `Step` gibi; imlec varinca basma hareketi yapar.
    Click(Rect),
    /// Suren adimi kaldirir; goz secebilsin diye en az kisa bir sure gorunmus olur.
    Hide,
}
impl From<Rect> for Mark {
    fn from(r: Rect) -> Self {
        Mark::Rect(r)
    }
}
impl From<(i32, i32)> for Mark {
    fn from((x, y): (i32, i32)) -> Self {
        Mark::Point(x, y)
    }
}

pub struct UiParts {
    pub stop: StopToken,
    pub physical: PhysicalLog,
    /// Ayri bir parcacikta, sirayla cagrilir; arayuzu bekletmez.
    pub on_event: Box<dyn Fn(UiEvent) + Send + Sync>,
}

#[derive(Debug, Clone)]
pub struct UiConfig {
    /// "ctrl+alt+space"; None: kisayol yok.
    pub hotkey: Option<String>,
    /// Gostergenin hedefe varma suresi; 0: bekletmez.
    pub pointer_ms: u32,
    /// Imlec hizi (`imlec_yuzdesi`); ayarlar sayfasindan calisirken de degisir.
    pub imlec_yuzde: u32,
    /// Cubugun yerinin saklandigi dosya; None: hatirlamaz.
    pub place_file: Option<PathBuf>,
    pub tray: bool,
    /// Oturum acilisinda calisacak komutun programdan sonraki kismi.
    pub autostart_args: String,
    pub mode: Mode,
    /// Dinamik ada gorunumu; false: eski cubuk.
    pub ada: bool,
    /// Ada bosta kucuk hap olarak dursun.
    pub ada_hap: bool,
    /// Ada siyah yerine yari saydam cam gorunsun.
    pub ada_cam: bool,
    /// Ekrana bakilirken kenarlarda cam cerceve.
    pub cam_kenar: bool,
    /// Adada yuz gorunsun.
    pub yuz: bool,
    /// Ajan sesli okurken o anki ses duzeyi (0-1).
    pub konusma: fn() -> Option<f32>,
    /// Sag Ctrl ile konusma.
    pub sag_ctrl: bool,
    /// Testler icin: pencereler ekranin disinda acilir.
    #[doc(hidden)]
    pub offscreen: bool,
}
impl Default for UiConfig {
    fn default() -> Self {
        let place = std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("Ajan").join("cubuk.txt"));
        Self {
            hotkey: Some("ctrl+alt+space".into()),
            pointer_ms: 420,
            imlec_yuzde: 100,
            place_file: place,
            tray: true,
            autostart_args: String::new(),
            mode: Mode::DryRun,
            ada: false,
            ada_hap: false,
            ada_cam: false,
            cam_kenar: true,
            yuz: true,
            konusma: || None,
            sag_ctrl: false,
            offscreen: false,
        }
    }
}

/// Kullanicinin sectigi hiz: yolun, olagan surenin yuzde kaci kadar surecegi.
pub fn imlec_yuzdesi(hiz: &str) -> u32 {
    match hiz {
        "yavas" => 230,
        "hizli" => 35,
        "anlik" => 12,
        _ => 100,
    }
}

/// Bir olayin islenmesi cokerse sonraki olaylar (devam et, komut, cikis) susmasin.
fn olay_ver(on_event: &(dyn Fn(UiEvent) + Send + Sync), e: UiEvent) {
    if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| on_event(e))).is_err() {
        eprintln!("arayuz olayi islenirken hata olustu");
    }
}

/// Arayuz parcacigindan disariya bilgi.
#[cfg(windows)]
#[derive(Debug, Default)]
pub(crate) struct Report {
    pub hotkey_error: Option<String>,
    pub excluded: bool,
    pub last_show: Option<Duration>,
    pub imlec_yuzde: u32,
}

#[cfg(windows)]
struct Inner {
    tx: mpsc::Sender<Cmd>,
    hub: isize,
    tid: ThreadId,
    thread: Mutex<Option<JoinHandle<()>>>,
    slot: Slot,
    ids: AtomicU64,
    stop: StopToken,
    pointer_ms: u32,
    /// Gostergenin son hedefi: yolun suresi buradan bulunur.
    pointer_at: Mutex<Option<(i32, i32)>>,
    report: Arc<Mutex<Report>>,
    duyuru: std::sync::OnceLock<Duyuru>,
}
/// Gosterilen sonucu ayrica alan islev.
type Duyuru = Box<dyn Fn(&str, bool) + Send + Sync>;
#[cfg(windows)]
impl Inner {
    fn send(&self, c: Cmd) -> bool {
        // Arayuz bittiyse kanal kapali olur; pencere yoksa uyandirma basarisizdir.
        self.tx.send(c).is_ok()
            && unsafe { PostMessageW(HWND(self.hub as _), pencere::WAKE, WPARAM(0), LPARAM(0)) }.is_ok()
    }
    fn quit(&self) {
        self.send(Cmd::Quit);
        let t = self.thread.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(t) = t {
            if std::thread::current().id() != self.tid {
                let _ = t.join();
            }
        }
    }
}
#[cfg(windows)]
impl Drop for Inner {
    fn drop(&mut self) {
        self.quit();
    }
}

/// Kopyalanabilir tutamac. `ask` disinda hicbir cagri beklemez.
#[cfg(windows)]
#[derive(Clone)]
pub struct Ui(Arc<Inner>, bool);

#[cfg(windows)]
impl Ui {
    pub fn start(parts: UiParts) -> Result<Ui> {
        Self::start_with(parts, UiConfig::default())
    }

    pub fn start_with(parts: UiParts, cfg: UiConfig) -> Result<Ui> {
        let (tx, rx) = mpsc::channel();
        let (events, inbox) = mpsc::channel::<UiEvent>();
        let on_event = parts.on_event;
        let fail = |e: std::io::Error| Error::Os(e.to_string());
        std::thread::Builder::new()
            .name("arayuz-olay".into())
            .spawn(move || inbox.iter().for_each(|e| olay_ver(&on_event, e)))
            .map_err(fail)?;
        let report = Arc::new(Mutex::new(Report { imlec_yuzde: cfg.imlec_yuzde, ..Report::default() }));
        let (ready, started) = mpsc::sync_channel(1);
        let (stop, pointer_ms, shared) = (parts.stop.clone(), cfg.pointer_ms, report.clone());
        let thread = std::thread::Builder::new()
            .name("arayuz".into())
            .spawn(move || pencere::run(App::parts(parts.stop, parts.physical, cfg, rx, events, shared), ready))
            .map_err(fail)?;
        let tid = thread.thread().id();
        let hub = started.recv().map_err(|_| Error::Os("arayüz parçacığı başlamadı".into()))??;
        Ok(Ui(Arc::new(Inner {
            tx,
            hub,
            tid,
            thread: Mutex::new(Some(thread)),
            slot: Slot::default(),
            ids: AtomicU64::new(1),
            stop,
            pointer_ms,
            pointer_at: Mutex::new(None),
            report,
            duyuru: Default::default(),
        }), false))
    }

    /// Pencereleri ve tepsi simgesini kaldirir. `on_event` icinde Ui kopyasi tutuluyorsa gereklidir.
    pub fn shutdown(&self) {
        self.0.quit();
    }

    pub fn show_bar(&self) {
        self.0.send(Cmd::Bar(true));
    }
    pub fn hide_bar(&self) {
        self.0.send(Cmd::Bar(false));
    }
    /// Cubugu ekranda tutarak yalniz odagi onceki pencereye birakir.
    pub fn yield_focus(&self) {
        self.0.send(Cmd::YieldFocus);
    }
    pub fn set_status(&self, s: Status) {
        self.0.send(Cmd::Status(s));
    }
    /// Ayni cubugun, soylenerek sorulan (`true`) ya da yazilan istege ait tutamaci: `notify` bunu sesli cevaba bildirir.
    pub fn istek_icin(&self, soylendi: bool) -> Ui {
        Ui(self.0.clone(), soylendi)
    }
    pub fn soylendi(&self) -> bool {
        self.1
    }
    /// Durum satirindaki kisa bilgi; bos metin siler.
    pub fn say(&self, text: &str) {
        self.0.send(Cmd::Say(text.to_owned()));
    }
    /// Sonucu gosterir: cubuk gizliyse odak almadan acilir. Model calisirken kullanma; cubuk tiklamalarin onune gecer.
    pub fn notify(&self, text: &str) {
        if let Some(d) = self.0.duyuru.get() {
            d(text, self.1);
        }
        self.0.send(Cmd::Notify(text.to_owned()));
    }
    /// Dinlerken gecen sure ve ses duzeyi (0-1); odak almaz, cubugu acmaz. `dinleme_bitti` ile kalkar.
    pub fn dinleme_goster(&self, sure: Duration, seviye: f32) {
        self.0.send(Cmd::Dinleme(Some((sure.as_secs() as u32, seviye)), !sure.is_zero()));
    }
    pub fn dinleme_bitti(&self) {
        self.0.send(Cmd::Dinleme(None, false));
    }
    /// Konusma surerken gecici metin; yalniz `dinleme_goster` ile `dinleme_bitti` arasinda gorunur.
    pub fn onizleme(&self, metin: &str) {
        self.0.send(Cmd::Onizleme(metin.to_owned()));
    }
    /// Canli kontrol: 0 kapali, 1 acik, 2 ogretmen.
    pub fn set_canli(&self, kip: u8) {
        self.0.send(Cmd::Canli(kip));
    }
    /// Uzun bir is suruyor (model dusunurken de).
    pub fn set_is(&self, on: bool) {
        self.0.send(Cmd::Is(on));
    }
    pub fn set_mode(&self, m: Mode) {
        self.0.send(Cmd::Mode(m));
    }
    /// Sayfanin kendi komutunu (`/ayarlar`, `/gecmis`, `/tema koyu`...) kullanici yazmis gibi yurutur.
    pub fn web_komutu(&self, komut: &str) {
        self.0.send(Cmd::Web(komut.to_owned()));
    }
    /// `notify` ile gosterilen her ileti buraya da verilir (sesli cevap). Bir kez baglanir.
    pub fn duyuru_bagla(&self, f: impl Fn(&str, bool) + Send + Sync + 'static) {
        let _ = self.0.duyuru.set(Box::new(f));
    }
    /// Ekran izleniyor isareti; cam kenar izlenen pencerenin (None: ondekinin) ekraninda durur.
    pub fn set_izleme(&self, on: bool, pencere: Option<isize>) {
        self.0.send(Cmd::Izleme(on, pencere));
    }
    /// Ekranin bu yeri okunuyor: cam kenar kisa sure belirir. `goruntu`: hemen ardindan goruntu alinacak;
    /// cerceve goruntuden dislanamiyorsa kalkmasi beklenir.
    pub fn ekrana_bak(&self, yer: Rect, goruntu: bool) {
        if self.0.send(Cmd::Bak(yer)) && goruntu && !self.capture_excluded() {
            std::thread::sleep(HIDE_WAIT);
        }
    }
    pub fn set_chat_mode(&self, on: bool) {
        self.0.send(Cmd::ChatMode(on));
    }
    /// Sonuc icin `hotkey_error`.
    pub fn set_hotkey(&self, combo: Option<&str>) {
        self.0.send(Cmd::Hotkey(combo.map(str::to_owned)));
    }
    /// Kisayol alinamadiysa nedeni.
    pub fn hotkey_error(&self) -> Option<String> {
        self.report(|r| r.hotkey_error.clone())
    }
    /// Pencereler ekran goruntulerinden gercekten dislandi mi.
    pub fn capture_excluded(&self) -> bool {
        self.report(|r| r.excluded)
    }
    /// Cubugun son acilisinda kisayol iletisinden cizimin bitmesine gecen sure.
    pub fn last_show(&self) -> Option<Duration> {
        self.report(|r| r.last_show)
    }
    fn report<T>(&self, f: impl FnOnce(&Report) -> T) -> T {
        f(&self.0.report.lock().unwrap_or_else(|e| e.into_inner()))
    }

    /// Hedefi gosterir ve hemen doner. Donen sure: eylemden once beklenmesi onerilen sure.
    pub fn show_target(&self, at: impl Into<Mark>, label: &str) -> Duration {
        let m = at.into();
        let to = match m {
            Mark::Rect(r) | Mark::Click(r) | Mark::Step(Some(r)) => Some(r.center()),
            Mark::Point(x, y) => Some((x, y)),
            Mark::Step(None) | Mark::Hide => None,
        };
        let travel = to.map_or(0, |to| {
            let from = self.0.pointer_at.lock().unwrap_or_else(|e| e.into_inner()).replace(to);
            yerlesim::glide_ms(from.unwrap_or_else(cizim::cursor), to).min(self.0.pointer_ms) * self.report(|r| r.imlec_yuzde) / 100
        });
        let sent = self.0.send(Cmd::Target(m, label.to_owned(), travel));
        Duration::from_millis(if sent { travel.into() } else { 0 })
    }
    /// Yapilan adimi `end_step`e dek gosterir ve hemen doner. Donen sure: imlecin hedefe varmasi.
    pub fn show_step(&self, at: Option<Rect>, label: &str, click: bool) -> Duration {
        self.show_target(at.filter(|_| click).map_or(Mark::Step(at), Mark::Click), label)
    }
    /// Pencereler goruntuden dislanamiyorsa sonraki yakalamaya girmesin diye kalkmasini bekler.
    pub fn end_step(&self) {
        if self.0.send(Cmd::Target(Mark::Hide, String::new(), 0)) && !self.capture_excluded() {
            std::thread::sleep(HIDE_WAIT);
        }
    }
    pub fn show_numbers(&self, elements: &[Element]) {
        self.0.send(Cmd::Numbers(elements.iter().map(|e| (e.no, e.rect)).collect()));
    }
    pub fn hide_numbers(&self) {
        self.0.send(Cmd::Numbers(Vec::new()));
    }
    /// Onceki sekillerin yerine gecer.
    pub fn draw(&self, shapes: Vec<Shape>) {
        self.0.send(Cmd::Draw(shapes));
    }
    /// Sekilleri, numaralari ve hedef gostergesini kaldirir.
    pub fn clear(&self) {
        self.0.send(Cmd::Clear);
    }
}

#[cfg(windows)]
impl Confirm for Ui {
    /// Ayni anda tek istek; ikincisi hemen false doner.
    fn ask(&self, req: &ConfirmRequest, stop: &StopToken, timeout: Duration) -> bool {
        let i = &self.0;
        let stopped = || stop.state() == GuardState::Stopped || i.stop.state() == GuardState::Stopped;
        if std::thread::current().id() == i.tid || stopped() {
            return false;
        }
        let Some(_slot) = i.slot.take() else { return false };
        let start = Instant::now();
        let (reply, answer) = mpsc::sync_channel(1);
        let id = i.ids.fetch_add(1, Ordering::Relaxed);
        if !i.send(Cmd::Ask { id, req: req.clone(), reply }) {
            return false;
        }
        let yes = loop {
            let left = timeout.saturating_sub(start.elapsed());
            if left.is_zero() || stopped() {
                break false;
            }
            match answer.recv_timeout(left.min(POLL)) {
                Ok(a) => break a,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                // Pencere acilamadi ya da arayuz bitti.
                Err(mpsc::RecvTimeoutError::Disconnected) => break false,
            }
        };
        i.send(Cmd::CloseCard(id));
        yes && !stopped()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn durum_nobetten_gelir() {
        assert_eq!(Status::Working.seen(GuardState::Stopped), Status::Stopped);
        assert_eq!(Status::Working.seen(GuardState::Paused), Status::Paused);
        assert_eq!(Status::Stopped.seen(GuardState::Ready), Status::Ready);
        assert_eq!(Status::Listening.seen(GuardState::Ready), Status::Listening);
    }
    #[test]
    fn cokme_sonraki_olayi_susturmaz() {
        let gelen = std::sync::Mutex::new(Vec::new());
        let on = |e: UiEvent| {
            if e == UiEvent::OpenSettings {
                panic!("deneme");
            }
            gelen.lock().unwrap().push(e);
        };
        std::thread::scope(|s| {
            s.spawn(|| [UiEvent::Stop, UiEvent::OpenSettings, UiEvent::Quit].into_iter().for_each(|e| {
                olay_ver(&on, e)
            }));
        });
        assert_eq!(*gelen.lock().unwrap(), [UiEvent::Stop, UiEvent::Quit]);
    }
    #[test]
    fn ui_paylasilabilir() {
        fn ok<T: Send + Sync + Clone>() {}
        ok::<Ui>();
    }
}

/// Belgeyi varsayilan uygulamada acar; calistirilabilir turu acmaz, klasorunde gosterir (`false`).
#[cfg(windows)]
pub fn dosya_ac(yol: &str) -> std::result::Result<bool, String> {
    let a = dosya::acma(yol).ok_or("dosya bulunamadı ya da yolu desteklenmiyor")?;
    dosya::gezgin(&a).spawn().map_err(|e| e.to_string())?;
    Ok(matches!(a, dosya::Acma::Ac(_)))
}

#[cfg(not(windows))]
pub fn dosya_ac(yol: &str) -> std::result::Result<bool, String> {
    // `-R` Finder'da gosterir, hicbir sey calistirmaz.
    std::process::Command::new("open").args(["-R", yol]).spawn().map_err(|e| e.to_string())?;
    Ok(false)
}
