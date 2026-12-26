//! Tum parcalarin paylastigi tipler ve arayuzler (sozlesme).
//! Koordinatlar her yerde sanal masaustunun FIZIKSEL pikselidir (per-monitor DPI v2).
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// SendInput kayitlarimizin dwExtraInfo etiketi; kancalar bununla kendi girdimizi ayirir.
pub const EVENT_TAG: usize = 0x414A_414E;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Rect { pub x: i32, pub y: i32, pub w: i32, pub h: i32 }
impl Rect {
    pub fn center(&self) -> (i32, i32) { (self.x + self.w / 2, self.y + self.h / 2) }
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && y >= self.y && x < self.x.saturating_add(self.w) && y < self.y.saturating_add(self.h)
    }
    pub fn is_empty(&self) -> bool { self.w <= 0 || self.h <= 0 }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// Kullanici iki kez Esc'ye basti; yalniz yerel devam ettirme kaldirir.
    Stopped,
    /// Kullanici fareye/klavyeye dokundu.
    Paused,
    /// Hedef degisti, kayboldu ya da belirsiz: yeniden bak.
    Stale(String),
    Blocked(String),
    Denied,
    NotFound(String),
    Unsupported(String),
    Timeout,
    Os(String),
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Stopped => write!(f, "durduruldu: kullanici iki kez Esc'ye basti"),
            Error::Paused => write!(f, "duraklatildi: kullanici fareyi veya klavyeyi kullaniyor"),
            Error::Stale(s) => write!(f, "ekran degisti, yeniden bak: {s}"),
            Error::Blocked(s) => write!(f, "engellendi: {s}"),
            Error::Denied => write!(f, "kullanici onay vermedi"),
            Error::NotFound(s) => write!(f, "bulunamadi: {s}"),
            Error::Unsupported(s) => write!(f, "desteklenmiyor: {s}"),
            Error::Timeout => write!(f, "zaman asimi"),
            Error::Os(s) => write!(f, "Windows hatasi: {s}"),
        }
    }
}
impl std::error::Error for Error {}
pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// Yalniz ne yapacagini soyler.
    DryRun,
    /// Gosterir ve anlatir, girdi gondermez.
    Guide,
    /// Yalniz secili uygulamada, fareyi oynatmadan.
    Background,
    /// Gercek fare ve klavye.
    Drive,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuardState { Ready, Paused, Stopped }

/// Durdurma bilgisi. Kancalar yazar; girdi gonderen her adim once `check` cagirir.
#[derive(Debug, Clone, Default)]
pub struct StopToken {
    state: Arc<AtomicU8>, epoch: Arc<AtomicU64>, esc: Arc<AtomicU64>,
    /// Alt gorev belirteci: ustteki durma/duraklama bunda da gorunur, bunun durmasi ustu etkilemez.
    ust: Option<Arc<StopToken>>,
}
impl StopToken {
    pub fn new() -> Self { Self::default() }
    /// Tek bir gorevi, butun ajani durdurmadan kesebilmek icin.
    pub fn alt(&self) -> Self { StopToken { ust: Some(Arc::new(self.clone())), ..Self::default() } }
    pub fn state(&self) -> GuardState {
        let ust = self.ust.as_ref().map_or(GuardState::Ready, |u| u.state());
        match (self.state.load(Ordering::SeqCst), ust) {
            (0, u) => u,
            (1, GuardState::Stopped) => GuardState::Stopped,
            (1, _) => GuardState::Paused,
            _ => GuardState::Stopped,
        }
    }
    pub fn check(&self) -> Result<()> {
        match self.state() { GuardState::Ready => Ok(()), GuardState::Paused => Err(Error::Paused), GuardState::Stopped => Err(Error::Stopped) }
    }
    /// Her durma/duraklamada artar: yarim kalan is, durum duzelse de surmesin diye karsilastirilir.
    pub fn epoch(&self) -> u64 { self.epoch.load(Ordering::SeqCst) + self.ust.as_ref().map_or(0, |u| u.epoch()) }
    pub fn pause(&self) {
        if self.state.compare_exchange(0, 1, Ordering::SeqCst, Ordering::SeqCst).is_ok() { self.epoch.fetch_add(1, Ordering::SeqCst); }
    }
    pub fn stop(&self) {
        if self.state.swap(2, Ordering::SeqCst) != 2 { self.epoch.fetch_add(1, Ordering::SeqCst); }
    }
    /// Is surerken basilan Esc sayisi: Esc'ye basan isin kendiliginden surmesini istemez.
    pub fn esc_sayisi(&self) -> u64 { self.esc.load(Ordering::SeqCst) + self.ust.as_ref().map_or(0, |u| u.esc_sayisi()) }
    pub fn esc_basildi(&self) { self.esc.fetch_add(1, Ordering::SeqCst); }
    /// Duraklama kalkana dek bekler. `true`: kullanici elini cekti, is surebilir. Durdurma, `esc`den (is basindaki
    /// `esc_sayisi`) sonra basilan Esc, `birak` ve `sinir`dan uzun kullanim `false` verir.
    pub fn el_bekle(&self, esc: u64, sinir: Duration, birak: impl Fn() -> bool) -> bool {
        let bas = std::time::Instant::now();
        loop {
            if self.esc_sayisi() != esc || birak() { return false; }
            match self.state() {
                GuardState::Ready => return true,
                GuardState::Stopped => return false,
                GuardState::Paused if bas.elapsed() >= sinir => return false,
                GuardState::Paused => std::thread::sleep(Duration::from_millis(15)),
            }
        }
    }
    /// Kullanici elini cekince; Stopped durumunu KALDIRMAZ.
    pub fn clear_pause(&self) { let _ = self.state.compare_exchange(1, 0, Ordering::SeqCst, Ordering::SeqCst); }
    /// Yalniz yerel, fiziksel kullanici eylemi cagirir. MCP'ye acilmaz.
    pub fn resume_by_user(&self) { self.state.store(0, Ordering::SeqCst); }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowInfo {
    pub hwnd: isize, pub pid: u32,
    /// Surec olusturma zamani (FILETIME): pid yeniden kullanimini yakalar.
    pub start_time: u64,
    /// Kucuk harf dosya adi, or. "notepad.exe".
    pub exe: String, pub title: String, pub rect: Rect, pub foreground: bool, pub elevated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target { Monitor(u32), Window(WindowInfo) }

#[derive(Debug, Clone)]
pub struct Frame {
    pub jpeg: Vec<u8>, pub width: u32, pub height: u32,
    /// Goruntunun masaustundeki alani (olceklemeden once).
    pub region: Rect,
    /// Olceklemeden onceki piksellerin ozeti.
    pub hash: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ElementAct { Invoke, Toggle, Select, Expand, Collapse, SetValue, Focus }

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Element {
    /// Bu listede 1'den baslayan numara.
    pub no: u32,
    /// button, field, document, link, tab, menuitem, cell, row, checkbox, radio, combobox, slider, text, image, window, group
    pub role: String,
    pub name: String,
    /// Parola alanlarinda her zaman None.
    pub value: Option<String>,
    pub rect: Rect, pub enabled: bool, pub focused: bool, pub password: bool,
    pub hwnd: isize, pub runtime_id: Vec<i32>, pub acts: Vec<ElementAct>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Button { #[default] Left, Right, Middle }

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "tur", rename_all = "snake_case")]
pub enum Action {
    ClickElement { no: u32, #[serde(default)] button: Button, #[serde(default = "one")] count: u8 },
    ClickPoint { x: i32, y: i32, #[serde(default)] button: Button, #[serde(default = "one")] count: u8 },
    SetText { no: u32, text: String },
    Type { text: String },
    /// "ctrl+s", "alt+f4", "enter"
    Key { combo: String },
    /// Cark adimi; dy>0 asagi, dx>0 saga.
    Scroll { dx: i32, dy: i32, at: Option<(i32, i32)> },
    Drag { from: (i32, i32), to: (i32, i32) },
    OpenApp { name: String },
    OpenUrl { url: String },
    FocusWindow { hwnd: isize },
    Wait { ms: u32 },
}
fn one() -> u8 { 1 }

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Risk { Allow, Confirm(String), Block(String) }

/// Guvenlik karari icin bilinen her sey.
#[derive(Debug, Clone, Copy)]
pub struct RiskContext<'a> {
    pub mode: Mode,
    pub window: Option<&'a WindowInfo>,
    /// Tiklanan veya yazilan oge (biliniyorsa).
    pub element: Option<&'a Element>,
    pub focused: Option<&'a Element>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfirmRequest {
    pub title: String, pub detail: String, pub needs_click: bool,
    /// Kullanici "tekrar onay sorma" dediyse sorulmadan gecebilir. Emin olunmayan her is `false`tur.
    pub siradan: bool,
}

/// Uzun kenari `max_edge`'e sigdiran boy; kucuk goruntu buyutulmez. Goruntulu ve goruntusuz bakis ayni olcegi kullanir.
pub fn sigdir(w: usize, h: usize, max_edge: usize) -> (usize, usize) {
    let long = w.max(h);
    if long <= max_edge {
        return (w, h);
    }
    let f = |v: usize| ((v * max_edge + long / 2) / long).max(1);
    (f(w), f(h))
}

pub trait Screen: Send + Sync {
    /// Uzun kenar `max_edge`'i gecmez. Window hedefinde yalniz o pencere; baska pencere icerigi asla sizmaz.
    fn capture(&self, target: &Target, max_edge: u32) -> Result<Frame>;
    /// Yalnizca bolge ve piksel ozetini (hash) dondurur; kucultme ve JPEG kodlama yapmaz.
    fn capture_hash(&self, target: &Target) -> Result<Option<(Rect, u64)>> {
        self.capture(target, 64).map(|f| Some((f.region, f.hash)))
    }
    fn monitors(&self) -> Result<Vec<Rect>>;
}
/// Her yontem girdi gondermeden once ve uzun islerde her adimda `stop.check()` + epoch denetler; hata halinde basili tuslari birakir.
pub trait Input: Send + Sync {
    fn click(&self, stop: &StopToken, x: i32, y: i32, button: Button, count: u8) -> Result<()>;
    fn type_text(&self, stop: &StopToken, text: &str) -> Result<()>;
    /// Panoyu hic kullanmadan, yalnizca tus/karakter gondererek yazar (parola yolu icin).
    fn type_secret(&self, stop: &StopToken, text: &str) -> Result<()> {
        self.type_text(stop, text)
    }
    fn key(&self, stop: &StopToken, combo: &str) -> Result<()>;
    fn scroll(&self, stop: &StopToken, dx: i32, dy: i32, at: Option<(i32, i32)>) -> Result<()>;
    fn drag(&self, stop: &StopToken, from: (i32, i32), to: (i32, i32)) -> Result<()>;
    fn release_all(&self);
}
pub trait Elements: Send + Sync {
    /// Gorunur, etkilesimli ve adli ogeler; en cok `limit`, okuma sirasinda, sureye bagli.
    fn list(&self, window: &WindowInfo, limit: usize, budget: Duration) -> Result<Vec<Element>>;
    /// Ayni ogeyi canli olarak yeniden bulur; yoksa veya belirsizse Stale.
    fn refind(&self, element: &Element) -> Result<Element>;
    /// Listede kesilen degerin tamami; parola alaninda ya da okunamiyorsa None.
    fn full_value(&self, _element: &Element) -> Result<Option<String>> {
        Ok(None)
    }
    fn at_point(&self, x: i32, y: i32) -> Result<Option<Element>>;
    fn focused(&self) -> Result<Option<Element>>;
    /// Odaktaki ogenin en yakin ust `Document` ogesinin Value adresi (tarayicida gecerli sayfa URL'i).
    fn focused_document_url(&self) -> Result<Option<(isize, String)>> {
        Ok(None)
    }
    fn act(&self, stop: &StopToken, element: &Element, act: ElementAct, text: Option<&str>) -> Result<()>;
}
pub trait Desktop: Send + Sync {
    /// Gorunur ust pencereler, onden arkaya.
    fn windows(&self) -> Result<Vec<WindowInfo>>;
    fn foreground(&self) -> Result<Option<WindowInfo>>;
    /// Pencere hala ayni surece ait mi; guncel bilgiyi dondurur.
    fn refresh(&self, w: &WindowInfo) -> Result<WindowInfo>;
    fn focus(&self, w: &WindowInfo) -> Result<()>;
    fn open_app(&self, name: &str) -> Result<()>;
    fn open_url(&self, url: &str) -> Result<()>;
}
pub trait Confirm: Send + Sync {
    /// true yalniz FIZIKSEL kullanici girdisiyle. Sure dolarsa, pencere acilamazsa false.
    fn ask(&self, req: &ConfirmRequest, stop: &StopToken, timeout: Duration) -> bool;
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn durma_duraklatmadan_ustun() {
        let t = StopToken::new();
        t.pause(); assert_eq!(t.check(), Err(Error::Paused));
        t.stop(); t.clear_pause(); assert_eq!(t.check(), Err(Error::Stopped));
        t.pause(); assert_eq!(t.state(), GuardState::Stopped);
        assert_eq!(t.epoch(), 2);
        t.resume_by_user(); assert!(t.check().is_ok());
    }
    #[test]
    fn el_bekle_kisa_dokunusu_bekler_esc_durdurma_ve_uzun_kullanimda_birakir() {
        let ms = Duration::from_millis;
        let ust = StopToken::new();
        let t = ust.alt();
        assert!(t.el_bekle(0, ms(0), || false), "duraklama yoksa beklemez");
        let sonra = |f: fn(&StopToken)| {
            let u = ust.clone();
            std::thread::spawn(move || { std::thread::sleep(ms(40)); f(&u) })
        };
        ust.pause();
        let i = sonra(|u| u.clear_pause());
        assert!(t.el_bekle(0, ms(5000), || false));
        i.join().unwrap();
        ust.pause();
        assert!(!t.el_bekle(0, ms(50), || false), "uzun kullanim");
        assert!(!t.el_bekle(0, ms(5000), || true), "birakildi");
        let i = sonra(|u| u.esc_basildi());
        assert!(!t.el_bekle(0, ms(5000), || false), "Esc");
        i.join().unwrap();
        ust.clear_pause();
        assert!(!t.el_bekle(0, ms(5000), || false) && t.el_bekle(1, ms(0), || false), "Esc'den sonra el cekilse de surmez");
        ust.pause();
        let (bas, i) = (std::time::Instant::now(), sonra(|u| u.stop()));
        assert!(!t.el_bekle(1, ms(5000), || false) && bas.elapsed() < ms(1000), "durdurma hemen");
        i.join().unwrap();
    }
    #[test]
    fn kenarlar() {
        let r = Rect { x: -10, y: 0, w: 20, h: 5 };
        assert!(r.contains(-10, 0) && !r.contains(10, 0)); assert_eq!(r.center(), (0, 2));
    }
}
