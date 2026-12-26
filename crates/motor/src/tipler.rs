//! Motorun disariya acik tipleri.
use ortak::*;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

pub const MIN_EDGE: u32 = 160;
pub const MAX_EDGE: u32 = 2576;
pub const MAX_ACTIONS: usize = 20;
pub const MAX_TEXT: usize = 10_000;
pub const MAX_WAIT_MS: u32 = 10_000;
pub const MAX_SCROLL: i32 = 100;
pub const MAX_URL: usize = 2048;

/// Yapilmak uzere olan adimin ekranda gosterilecek hali. Yazilan metin ve adres burada yoktur.
#[derive(Debug, Clone, Copy)]
pub struct Cue<'a> {
    /// Hedefin yeri; 1x1 ise bir nokta, yoksa adimin ekranda yeri yok (uygulama acma).
    pub rect: Option<Rect>,
    /// "Tıklıyor", "Yazıyor", "Enter"...
    pub verb: &'a str,
    /// Hedefin adi; parola alaninda verilmez. Ekrandan gelir, guvenilmez.
    pub name: Option<&'a str>,
    pub window: Option<&'a WindowInfo>,
    pub click: bool,
    /// `None` gelene dek kalsin; degilse (Goster kipi) kendi kendine soner.
    pub hold: bool,
}
/// Adimi ekranda gosterir, `None` ile kaldirir; beklemeden donmelidir. Donen sure: gostergenin hedefe varmasi.
pub type PointerFn = Arc<dyn Fn(Option<Cue<'_>>) -> Duration + Send + Sync>;
/// (acilir pencere hwnd, hedef pencere hwnd) -> ona mi ait.
pub type PopupFn = Arc<dyn Fn(isize, isize) -> bool + Send + Sync>;
/// `risk` onay istediyse, o neden kullanicinin otomatik izniyle sorulmadan gecebilir mi?
pub type SiradanFn = Arc<dyn Fn(&Action, &RiskContext, &str) -> bool + Send + Sync>;
pub type RiskFn = Arc<dyn Fn(&Action, &RiskContext) -> Risk + Send + Sync>;

#[derive(Clone)]
pub struct Parts {
    pub screen: Arc<dyn Screen>,
    pub input: Arc<dyn Input>,
    pub elements: Arc<dyn Elements>,
    pub desktop: Arc<dyn Desktop>,
    pub confirm: Arc<dyn Confirm>,
    pub risk: RiskFn,
    pub stop: StopToken,
    /// Motor girdi gonderirken true. Onay sorulurken false: o sirada dokunmak duraklatmamali.
    pub active: Arc<dyn Fn(bool) + Send + Sync>,
}

#[derive(Debug, Clone)]
pub struct Config {
    pub mode: Mode,
    /// "notepad.exe" ya da "notepad": yalniz bu uygulama gorulur ve kullanilir.
    pub only_app: Option<String>,
    pub max_edge: u32,
    /// Onayin suresi; kullanici fareyi ya da klavyeyi kullanirken de en cok bu kadar beklenir.
    pub confirm_timeout: Duration,
    pub log_path: Option<PathBuf>,
}

#[derive(Debug, Clone)]
pub struct ObserveOptions {
    pub previous_id: Option<u64>,
    /// false: yalniz oge listesi; koordinatlar yine gecerlidir.
    pub image: bool,
    pub window: Option<isize>,
    pub max_edge: Option<u32>,
}
impl Default for ObserveOptions {
    fn default() -> Self {
        ObserveOptions { previous_id: None, image: true, window: None, max_edge: None }
    }
}

/// Goruntu ile masaustu arasindaki olcek.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct View {
    pub region: Rect,
    pub width: u32,
    pub height: u32,
}
impl View {
    /// Goruntu pikselinin ortasina denk gelen masaustu pikseli; disaridaysa None.
    pub fn to_screen(&self, x: i64, y: i64) -> Option<(i32, i32)> {
        let axis = |p: i64, n: u32, origin: i32, len: i32| {
            let n = n as i64;
            (p >= 0 && p < n).then(|| (origin as i64 + (2 * p + 1) * len as i64 / (2 * n)) as i32)
        };
        Some((
            axis(x, self.width, self.region.x, self.region.w)?,
            axis(y, self.height, self.region.y, self.region.h)?,
        ))
    }
    /// `to_image`in tersi; goruntunun disina tasan cizim de cevrilir.
    pub fn from_image(&self, r: Rect) -> Rect {
        let axis = |p: i32, n: u32, len: i32| (p as i64 * len as i64 / (n as i64).max(1)) as i32;
        Rect {
            x: axis(r.x, self.width, self.region.w).saturating_add(self.region.x),
            y: axis(r.y, self.height, self.region.h).saturating_add(self.region.y),
            w: axis(r.w, self.width, self.region.w),
            h: axis(r.h, self.height, self.region.h),
        }
    }
    pub fn to_image(&self, r: Rect) -> Rect {
        let axis = |p: i32, n: u32, len: i32| (p as i64 * n as i64 / len.max(1) as i64) as i32;
        Rect {
            x: axis(r.x.saturating_sub(self.region.x), self.width, self.region.w),
            y: axis(r.y.saturating_sub(self.region.y), self.height, self.region.h),
            w: axis(r.w, self.width, self.region.w),
            h: axis(r.h, self.height, self.region.h),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LookTiming {
    pub capture_ms: u64,
    pub list_ms: u64,
    pub total_ms: u64,
}

#[derive(Debug, Clone)]
pub struct Observation {
    pub id: u64,
    /// Degismediyse ya da istenmediyse None.
    pub frame: Option<Frame>,
    pub view: Option<View>,
    /// Kutular masaustu pikselidir.
    pub elements: Vec<Element>,
    pub window: Option<WindowInfo>,
    pub unchanged: bool,
    pub notes: Vec<String>,
    pub timing: LookTiming,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StepStatus {
    Done,
    /// DryRun/Guide: yapilmadi, yalniz anlatildi.
    Planned,
    Failed(Error),
    Skipped,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepResult {
    pub index: usize,
    pub kind: &'static str,
    pub status: StepStatus,
    pub message: String,
    pub ms: u64,
}

#[derive(Debug, Clone)]
pub struct ActOutcome {
    pub steps: Vec<StepResult>,
    /// Bir sey gonderildiyse ya da ekran eskidiyse yeni bakis. Yoksa eski id gecerli kalir.
    pub observation: Option<Observation>,
    pub settle_ms: u64,
    pub total_ms: u64,
}
impl ActOutcome {
    pub fn ok(&self) -> bool {
        self.steps.iter().all(|s| matches!(s.status, StepStatus::Done | StepStatus::Planned))
    }
}

#[derive(Debug, Clone, Default)]
pub struct Cancel(Arc<AtomicBool>);
impl Cancel {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

#[derive(Debug, Clone)]
pub struct ActOptions {
    /// Donen yeni bakista goruntu olsun mu.
    pub image: bool,
    pub cancel: Cancel,
}
impl Default for ActOptions {
    fn default() -> Self {
        ActOptions { image: true, cancel: Cancel::default() }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OverlayTone {
    #[default]
    Accent,
    Ok,
    Warn,
    Stop,
}

#[derive(Debug, Clone, PartialEq)]
pub enum OverlayShape {
    Box { rect: Rect, tone: OverlayTone },
    Circle { x: i32, y: i32, r: i32, tone: OverlayTone },
    Arrow { from: (i32, i32), to: (i32, i32), tone: OverlayTone },
    Label { x: i32, y: i32, text: String, tone: OverlayTone },
}

/// `Some(sekiller)` ekrana cizer; `None` ekrandaki cizimleri temizler.
pub type OverlayFn = Arc<dyn Fn(Option<Vec<OverlayShape>>) + Send + Sync>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub mode: Mode,
    pub guard: GuardState,
    pub busy: bool,
    pub latest_id: Option<u64>,
    pub only_app: Option<String>,
}

pub(crate) fn kind(a: &Action) -> &'static str {
    match a {
        Action::ClickElement { .. } | Action::ClickPoint { .. } => "tikla",
        Action::SetText { .. } | Action::Type { .. } => "yaz",
        Action::Key { .. } => "tus",
        Action::Scroll { .. } => "kaydir",
        Action::Drag { .. } => "surukle",
        Action::OpenApp { .. } => "uygulama_ac",
        Action::OpenUrl { .. } => "adres_ac",
        Action::FocusWindow { .. } => "pencere_sec",
        Action::Wait { .. } => "bekle",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cizim_goruntuden_ekrana_doner() {
        let v = View { region: Rect { x: 300, y: 100, w: 1600, h: 900 }, width: 800, height: 450 };
        let r = Rect { x: 700, y: 300, w: 200, h: 100 };
        assert_eq!(v.to_image(r), Rect { x: 200, y: 100, w: 100, h: 50 });
        assert_eq!(v.from_image(v.to_image(r)), r);
    }
}
