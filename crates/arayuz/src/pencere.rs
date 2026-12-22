//! Arayuz parcacigi: gizli merkez pencere, mesaj dongusu, komutlar ve zamanlayicilar.
//! Gorunen bir sey yokken zamanlayici calismaz.
use crate::cizim::*;
use crate::cubuk::{self, Bar};
use crate::kart::{self, Card};
use crate::katman::Overlay;
use crate::metin::one_line;
use crate::onay::{Attempt, Via};
use crate::tepsi::{self, Tray};
use crate::{kisayol, os_err, Mark, Report, Shape, Status, UiConfig, UiEvent};
use giris::PhysicalLog;
use ortak::{ConfirmRequest, Error, GuardState, Mode, Rect, Result, StopToken, EVENT_TAG};
use std::cell::{Cell, OnceCell, RefCell};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::rc::Rc;
use std::sync::{mpsc, Arc, Mutex};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Input::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub(crate) const WAKE: u32 = WM_APP + 1;
const FRAME: u32 = WM_APP + 40;
pub(crate) const TRAY: u32 = WM_APP + 2;
pub(crate) const WEB_IPC: u32 = WM_APP + 3;
const HOTKEY: i32 = 1;
const T_POLL: usize = 1;
const POLL_MS: u32 = 60;

const HUB_CLASS: PCWSTR = w!("Ajan.Arayuz.Merkez");
const LAYER_CLASS: PCWSTR = w!("Ajan.Arayuz.Katman");

pub(crate) enum Cmd {
    Ask { id: u64, req: ConfirmRequest, reply: mpsc::SyncSender<bool> },
    CloseCard(u64),
    Bar(bool),
    /// Cubugu gizlemeden klavye odagini onceki pencereye geri verir (is yaparken gorunur kalir).
    YieldFocus,
    Status(Status),
    Say(String),
    /// Bilgiyi yazar ve cubugu odak almadan acar.
    Notify(String),
    /// Dinlerken gecen saniye ve ses duzeyi; None: dinleme bitti.
    Dinleme(Option<(u32, f32)>),
    Onizleme(String),
    Mode(Mode),
    /// Yalniz sayfanin yurutebildigi komut (`/ayarlar`, `/gecmis`...).
    Web(String),
    ChatMode(bool),
    Hotkey(Option<String>),
    /// Son deger: yolun suresi (ms).
    Target(Mark, String, u32),
    Numbers(Vec<(u32, Rect)>),
    Draw(Vec<Shape>),
    Clear,
    Quit,
}

/// Parcaciga tasinan her sey.
pub(crate) struct Parts {
    stop: StopToken,
    physical: PhysicalLog,
    cfg: UiConfig,
    rx: mpsc::Receiver<Cmd>,
    events: mpsc::Sender<UiEvent>,
    report: Arc<Mutex<Report>>,
}

pub(crate) struct App {
    pub hub: Cell<HWND>,
    pub stop: StopToken,
    pub physical: PhysicalLog,
    pub cfg: UiConfig,
    pub gfx: Gfx,
    pub theme: Cell<Theme>,
    pub mode: Cell<Mode>,
    pub chat_mode: Cell<bool>,
    pub dinleme: Cell<Option<(u32, f32)>>,
    pub note: RefCell<String>,
    pub hotkey: RefCell<Option<String>>,
    pub bar: OnceCell<Bar>,
    /// Pencere mesajlari yeniden girebilir: hicbir odunc Win32 cagrisi boyunca tutulmaz.
    pub card: RefCell<Option<Rc<Card>>>,
    pub tray: Tray,
    status: Cell<Status>,
    /// Son cizilen durum.
    seen: Cell<Status>,
    // Katman pencerelerinin yordami DefWindowProc'tur; yeniden girmez.
    pub(crate) overlay: RefCell<Overlay>,
    pacer: Pacer,
    rx: mpsc::Receiver<Cmd>,
    events: mpsc::Sender<UiEvent>,
    report: Arc<Mutex<Report>>,
    quitting: Cell<bool>,
    taskbar_created: u32,
}

/// Gosterge oynarken her ekran yenilenmesinde bir kare ister: zamanlayici 15 ms'de bir atladigi icin takilir.
#[derive(Default)]
struct Pacer {
    shared: Arc<PacerState>,
    thread: OnceCell<Option<std::thread::JoinHandle<()>>>,
}
#[derive(Default)]
struct PacerState {
    on: AtomicBool,
    /// Istenen kare daha islenmedi.
    waiting: AtomicBool,
    quit: AtomicBool,
}
impl Pacer {
    fn set(&self, hub: HWND, on: bool) {
        if self.shared.on.swap(on, Ordering::SeqCst) == on || !on {
            return;
        }
        let (s, hub) = (self.shared.clone(), hub.0 as isize);
        let t = self.thread.get_or_init(|| {
            std::thread::Builder::new()
                .name("arayuz-kare".into())
                .spawn(move || {
                    while !s.quit.load(Ordering::SeqCst) {
                        if !s.on.load(Ordering::SeqCst) {
                            std::thread::park();
                            continue;
                        }
                        let start = Instant::now();
                        let ok = unsafe { DwmFlush() }.is_ok();
                        // Ekran kapaliyken hemen donebilir.
                        if !ok || start.elapsed() < Duration::from_millis(1) {
                            std::thread::sleep(Duration::from_millis(7));
                        }
                        if !s.waiting.swap(true, Ordering::SeqCst) {
                            let sent = unsafe { PostMessageW(HWND(hub as _), FRAME, WPARAM(0), LPARAM(0)) };
                            if sent.is_err() {
                                s.waiting.store(false, Ordering::SeqCst);
                            }
                        }
                    }
                })
                .ok()
        });
        if let Some(t) = t {
            t.thread().unpark();
        }
    }
}
impl Drop for Pacer {
    fn drop(&mut self) {
        self.shared.quit.store(true, Ordering::SeqCst);
        if let Some(Some(t)) = self.thread.get() {
            t.thread().unpark();
        }
    }
}

thread_local! {
    static APP: RefCell<Option<Rc<App>>> = const { RefCell::new(None) };
}
pub(crate) fn app() -> Option<Rc<App>> {
    APP.with(|a| a.try_borrow().ok().and_then(|a| a.clone()))
}

/// Pencere yordamlarinin ortak kabugu. Panik parcacigi bitirir; bekleyen onay false olur.
pub(crate) fn guarded(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM, f: impl FnOnce(&App) -> Option<isize>) -> LRESULT {
    let out = catch_unwind(AssertUnwindSafe(|| app().and_then(|a| f(&a)))).unwrap_or_else(|_| {
        unsafe { PostQuitMessage(1) };
        None
    });
    match out {
        Some(v) => LRESULT(v),
        None => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

/// Su an islenen girdi iletisini kim uretti.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Origin {
    User,
    /// SendInput/PostMessage ya da bizim etiketimiz.
    Injected,
    Unknown,
}
pub(crate) fn origin() -> Origin {
    let mut s = INPUT_MESSAGE_SOURCE::default();
    unsafe {
        if GetMessageExtraInfo().0 as usize == EVENT_TAG {
            return Origin::Injected;
        }
        match GetCurrentInputMessageSource(&mut s) {
            Ok(()) if s.originId == IMO_INJECTED => Origin::Injected,
            Ok(()) if s.originId == IMO_HARDWARE => Origin::User,
            _ => Origin::Unknown,
        }
    }
}
/// Imleci bu pencerenin ustune en son kim getirdi.
#[derive(Default)]
pub(crate) struct Pointer {
    at: Cell<(i32, i32)>,
    agent: Cell<bool>,
}
impl Pointer {
    pub(crate) fn start(&self, suspect: bool) {
        self.at.set(cursor());
        self.agent.set(suspect);
    }
    /// WM_MOUSEMOVE islenirken cagrilir.
    pub(crate) fn moved(&self) {
        let now = cursor();
        self.agent.set(moved_by_agent(self.agent.get(), origin(), self.at.replace(now) != now));
    }
    pub(crate) fn by_agent(&self) -> bool {
        self.agent.get()
    }
}
/// Yeri degismeyen hareketi Windows uretir (pencere acilinca); bir sey kanitlamaz.
fn moved_by_agent(was: bool, from: Origin, changed: bool) -> bool {
    match from {
        Origin::Injected => true,
        _ if changed => false,
        _ => was,
    }
}
/// Tiklama iletisini onay kuralinin girdisine cevirir; (x, y) istemci koordinati.
pub(crate) fn click_attempt(hwnd: HWND, x: i32, y: i32, moved_by_agent: bool) -> Attempt {
    let mut p = POINT { x, y };
    let under = unsafe {
        let _ = ClientToScreen(hwnd, &mut p);
        WindowFromPoint(p).0 as isize
    };
    attempt(hwnd, Via::Click { x: p.x, y: p.y, under, moved_by_agent })
}
pub(crate) fn attempt(hwnd: HWND, via: Via) -> Attempt {
    Attempt {
        hwnd: hwnd.0 as isize,
        via,
        tick: unsafe { GetMessageTime() } as u32,
        injected: origin() == Origin::Injected,
        now: Instant::now(),
    }
}
pub(crate) fn to_screen(hwnd: HWND, r: Rect) -> Rect {
    let mut p = POINT { x: r.x, y: r.y };
    unsafe {
        let _ = ClientToScreen(hwnd, &mut p);
    }
    Rect { x: p.x, y: p.y, ..r }
}
pub(crate) fn point(lp: LPARAM) -> (i32, i32) {
    (i32::from(lp.0 as i16), i32::from((lp.0 >> 16) as i16))
}
pub(crate) fn redraw(hwnd: HWND) {
    unsafe {
        let _ = InvalidateRect(hwnd, None, false);
    }
}
pub(crate) fn track_leave(hwnd: HWND) {
    let mut t = TRACKMOUSEEVENT {
        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
        dwFlags: TME_LEAVE,
        hwndTrack: hwnd,
        dwHoverTime: 0,
    };
    unsafe {
        let _ = TrackMouseEvent(&mut t);
    }
}
/// Yuvarlak kose: Windows 11'de DWM, oncesinde pencere bolgesi.
/// Windows 11 gercek buzlu cam (Acrylic) + yumusak golge + puruzsuz yuvarlak koseler.
pub(crate) fn glass_window(hwnd: HWND, dark: bool) {
    unsafe {
        // Onceki piksel-kirpma bolgesini kaldir ki DWM puruzsuz kose + golge cizebilsin.
        let _ = SetWindowRgn(hwnd, HRGN::default(), true);
        let dark_val: BOOL = if dark { TRUE } else { FALSE };
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark_val as *const _ as _,
            size_of_val(&dark_val) as u32,
        );
        let pref = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &pref as *const _ as _,
            size_of_val(&pref) as u32,
        );
        // DWMSBT_TRANSIENTWINDOW: resmi Windows 11 buzlu cam (Acrylic) bulanikligi —
        // DWMWA_COLOR_NONE ve ultra-hafif CSS tonuyla kenarsiz, okunakli ve koyu/acik uyumlu.
        let backdrop = DWMSBT_TRANSIENTWINDOW;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_SYSTEMBACKDROP_TYPE,
            &backdrop as *const _ as _,
            size_of_val(&backdrop) as u32,
        );
        let border_none: u32 = 0xFFFF_FFFE;
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_BORDER_COLOR, &border_none as *const _ as _, 4);
        let margins = MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 };
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
    }
}

pub(crate) fn round(hwnd: HWND, t: &Theme, w: i32, h: i32, radius: i32) {
    unsafe {
        let pref = DWMWCP_ROUND;
        let size = size_of_val(&pref) as u32;
        if DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &pref as *const _ as _, size).is_ok() {
            let line = colorref(t.line);
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_BORDER_COLOR, &line as *const _ as _, 4);
        } else {
            SetWindowRgn(hwnd, CreateRoundRectRgn(0, 0, w + 1, h + 1, radius * 2, radius * 2), true);
        }
    }
}
/// WM_PAINT; cizim basarisizsa false.
pub(crate) fn paint_window(app: &App, hwnd: HWND, f: impl FnOnce(&Pen)) -> bool {
    let (mut ps, mut r) = (PAINTSTRUCT::default(), RECT::default());
    unsafe {
        let dc = BeginPaint(hwnd, &mut ps);
        let _ = GetClientRect(hwnd, &mut r);
        let ok = app.gfx.paint(dc, r.right, r.bottom, f).is_ok();
        let _ = EndPaint(hwnd, &ps);
        ok
    }
}
/// Bekleyen cizimi hemen yapar. Ekran disindaki (test) pencereye Windows WM_PAINT gondermez.
pub(crate) fn paint_now(app: &App, hwnd: HWND) {
    unsafe {
        let _ = UpdateWindow(hwnd);
        if app.cfg.offscreen {
            SendMessageW(hwnd, WM_PAINT, WPARAM(0), LPARAM(0));
        }
    }
}
/// Odagi geri verilecek pencere: bizim pencerelerimiz disindaki on plan.
pub(crate) fn other_foreground() -> Option<HWND> {
    unsafe {
        let h = GetForegroundWindow();
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        (!h.is_invalid() && pid != std::process::id()).then_some(h)
    }
}
/// `from` hala on plandaysa odagi onceki pencereye verir; kullanici baska yere gectiyse dokunmaz.
pub(crate) fn give_back(from: HWND, to: Option<HWND>) {
    unsafe {
        if let Some(to) = to {
            if same(GetForegroundWindow(), from) && IsWindow(to).as_bool() {
                let _ = SetForegroundWindow(to);
            }
        }
    }
}

/// Yetki sirasi.
pub(crate) fn rank(m: Mode) -> u8 {
    match m {
        Mode::DryRun => 0,
        Mode::Guide => 1,
        Mode::Background => 2,
        Mode::Drive => 3,
    }
}
pub(crate) fn mode_allowed(now: Mode, want: Mode, physical: bool) -> bool {
    physical || rank(want) <= rank(now)
}

impl App {
    pub(crate) fn parts(
        stop: StopToken,
        physical: PhysicalLog,
        cfg: UiConfig,
        rx: mpsc::Receiver<Cmd>,
        events: mpsc::Sender<UiEvent>,
        report: Arc<Mutex<Report>>,
    ) -> Parts {
        Parts { stop, physical, cfg, rx, events, report }
    }

    pub(crate) fn build(p: Parts) -> Result<Rc<App>> {
        unsafe {
            let class = |name, proc: WNDPROC, style| -> Result<()> {
                let c = WNDCLASSW {
                    style,
                    lpfnWndProc: proc,
                    hInstance: GetModuleHandleW(None).map_err(|e| os_err("GetModuleHandleW", e))?.into(),
                    hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                    lpszClassName: name,
                    ..Default::default()
                };
                // Sinif surec boyunca yasar; ikinci Ui ayni sinifi kullanir.
                if RegisterClassW(&c) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
                    return Err(crate::last_err("RegisterClassW"));
                }
                Ok(())
            };
            class(HUB_CLASS, Some(hub_proc), WNDCLASS_STYLES(0))?;
            class(LAYER_CLASS, Some(layer_proc), WNDCLASS_STYLES(0))?;
            class(kart::CLASS, Some(kart::proc), CS_DROPSHADOW)?;
            class(cubuk::CLASS, Some(cubuk::proc), CS_DROPSHADOW)?;
        }
        let app = Rc::new(App {
            hub: Cell::new(HWND::default()),
            stop: p.stop,
            physical: p.physical,
            gfx: Gfx::new()?,
            theme: Cell::new(theme()),
            mode: Cell::new(p.cfg.mode),
            chat_mode: Cell::new(false),
            dinleme: Cell::new(None),
            note: RefCell::default(),
            hotkey: RefCell::default(),
            bar: OnceCell::new(),
            card: RefCell::new(None),
            tray: Tray::default(),
            status: Cell::default(),
            seen: Cell::default(),
            overlay: RefCell::new(Overlay::new(LAYER_CLASS)?),
            pacer: Pacer::default(),
            cfg: p.cfg,
            rx: p.rx,
            events: p.events,
            report: p.report,
            quitting: Cell::new(false),
            taskbar_created: unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) },
        });
        APP.with(|a| *a.borrow_mut() = Some(app.clone()));
        // Gizli ust pencere: TaskbarCreated yalniz ust pencerelere yayinlanir.
        let hub = create(HUB_CLASS, WS_EX_TOOLWINDOW, WS_POPUP, Rect::default(), HWND::default())?;
        app.hub.set(hub);
        exclude(hub);
        unsafe {
            // Yonetici olarak calisirken de Explorer'in yayini gelsin.
            let _ = ChangeWindowMessageFilterEx(hub, app.taskbar_created, MSGFLT_ALLOW, None);
        }
        let bar = Bar::new(&app)?;
        let excluded = app.overlay.borrow().excluded() && bar.excluded;
        let _ = app.bar.set(bar);
        app.report(|r| r.excluded = excluded);
        app.seen.set(app.view());
        app.set_hotkey(app.cfg.hotkey.clone());
        if app.cfg.tray {
            app.tray.update(&app);
        }
        Ok(app)
    }

    pub(crate) fn report(&self, f: impl FnOnce(&mut Report)) {
        f(&mut self.report.lock().unwrap_or_else(|e| e.into_inner()));
    }
    pub(crate) fn emit(&self, e: UiEvent) {
        let _ = self.events.send(e);
    }
    /// Kullanicinin gordugu durum.
    pub(crate) fn view(&self) -> Status {
        self.status.get().seen(self.stop.state())
    }

    /// Durdurma herkesten kabul edilir; once jeton, sonra olay.
    pub(crate) fn request_stop(&self) {
        self.stop.stop();
        self.emit(UiEvent::Stop);
        self.sync();
    }
    pub(crate) fn request_resume(&self, physical: bool) {
        if physical {
            self.emit(UiEvent::ResumeByUser);
        } else {
            self.say("Devam etmek için fareyle tıkla.");
        }
    }
    pub(crate) fn request_mode(&self, want: Mode, physical: bool) {
        if want == self.mode.get() {
        } else if mode_allowed(self.mode.get(), want, physical) {
            self.emit(UiEvent::ModeRequest(want));
        } else {
            self.say("Yetkiyi artırmak için menüden fareyle seç.");
        }
    }
    pub(crate) fn say(&self, text: &str) {
        *self.note.borrow_mut() = one_line(text, 160);
        self.refresh();
    }

    fn refresh(&self) {
        if let Some(b) = self.bar.get() {
            redraw(b.hwnd);
            b.sync_web(self);
        }
        if self.cfg.tray {
            self.tray.update(self);
        }
    }

    /// Durum degistiyse yansitir, durduysa her seyi kaldirir, zamanlayicilari ayarlar.
    pub(crate) fn sync(&self) {
        if self.stop.state() == GuardState::Stopped {
            self.overlay.borrow_mut().clear();
            self.finish_card(false);
        }
        let v = self.view();
        if self.seen.replace(v) != v {
            let below = self.card_window();
            self.overlay.borrow_mut().set_halo(&self.gfx, v == Status::Working && !self.cfg.offscreen, below);
            self.refresh();
        }
        let (visible, moving) = {
            let o = self.overlay.borrow();
            (o.visible(), o.moving())
        };
        let bar = self.bar.get().is_some_and(|b| b.visible.get());
        if bar && !self.cfg.offscreen {
            if let Some(b) = self.bar.get() {
                b.update_ambient(false);
            }
        }
        // Cubuk gizlense de dugmenin birakildigi gorulmeli.
        let mic = self.bar.get().is_some_and(|b| b.mic_yokla(self));
        let poll = visible || bar || mic || self.card.borrow().is_some();
        self.timer(T_POLL, poll.then_some(POLL_MS));
        self.pacer.set(self.hub.get(), moving);
    }
    fn timer(&self, id: usize, every: Option<u32>) {
        unsafe {
            match every {
                Some(ms) => {
                    SetTimer(self.hub.get(), id, ms, None);
                }
                None => {
                    let _ = KillTimer(self.hub.get(), id);
                }
            }
        }
    }

    pub(crate) fn finish_card(&self, yes: bool) {
        let card = self.card.borrow_mut().take();
        if let Some(c) = card {
            c.finish(yes);
        }
    }
    fn card_window(&self) -> Option<HWND> {
        self.card.borrow().as_ref().map(|c| c.hwnd)
    }

    fn set_hotkey(&self, combo: Option<String>) {
        unsafe {
            let _ = UnregisterHotKey(self.hub.get(), HOTKEY);
        }
        let result = match &combo {
            None => Ok(()),
            Some(c) => kisayol::parse(c).and_then(|(mods, vk)| {
                unsafe { RegisterHotKey(self.hub.get(), HOTKEY, mods | MOD_NOREPEAT, vk) }
                    .map_err(|_| format!("{} başka bir programda kullanılıyor", kisayol::pretty(c)))
            }),
        };
        let error = result.err();
        *self.hotkey.borrow_mut() = combo.filter(|_| error.is_none()).map(|c| kisayol::pretty(&c));
        if let Some(e) = &error {
            self.say(&format!("Kısayol alınamadı: {e}"));
        }
        self.report(|r| r.hotkey_error = error);
    }
    fn hotkey_pressed(&self, t0: Instant) {
        let card = self.card.borrow().clone();
        if let Some(c) = card {
            c.focus();
        } else if let Some(b) = self.bar.get() {
            b.toggle(self);
            if b.visible.get() {
                self.report(|r| r.last_show = Some(t0.elapsed()));
            }
        }
        self.sync();
    }

    fn handle(&self, c: Cmd) {
        let bar = || self.bar.get().expect("cubuk kurulu");
        let stopped = self.stop.state() == GuardState::Stopped;
        match c {
            Cmd::Ask { id, req, reply } => {
                // Kart kurulamazsa `reply` dusar; soran taraf false alir.
                if !stopped && self.card.borrow().is_none() {
                    Card::open(self, id, &req, reply);
                }
            }
            Cmd::CloseCard(id) => {
                if self.card.borrow().as_ref().is_some_and(|c| c.id == id) {
                    self.finish_card(false);
                }
            }
            Cmd::Bar(true) => {
                let t0 = Instant::now();
                bar().show(self, true);
                self.report(|r| r.last_show = Some(t0.elapsed()));
            }
            Cmd::Bar(false) => bar().hide(),
            Cmd::YieldFocus => {
                if let Some(b) = self.bar.get() {
                    b.yield_focus();
                }
            }
            Cmd::Status(s) => self.status.set(s),
            Cmd::Say(s) => {
                self.say(&s);
                if let Some(b) = self.bar.get() {
                    b.push_web_say(&s, false);
                }
            }
            Cmd::Notify(s) => {
                self.say(&s);
                if let Some(b) = self.bar.get() {
                    b.push_web_say(&s, true);
                }
                if !stopped {
                    bar().show(self, false);
                }
            }
            Cmd::Dinleme(d) => {
                let once = self.dinleme.replace(d);
                bar().dinleme_yansit(d, once.map(|o| o.0) != d.map(|o| o.0));
                return;
            }
            Cmd::Onizleme(m) => {
                if self.dinleme.get().is_some() {
                    bar().push_onizleme(&m);
                }
                return;
            }
            Cmd::Mode(m) => {
                self.mode.set(m);
                self.refresh();
            }
            Cmd::Web(k) => {
                if !stopped {
                    bar().show(self, false);
                }
                if let Some(b) = self.bar.get() {
                    b.web_komutu(&k);
                }
            }
            Cmd::ChatMode(on) => {
                self.chat_mode.set(on);
                self.refresh();
            }
            Cmd::Hotkey(h) => self.set_hotkey(h),
            Cmd::Clear => self.overlay.borrow_mut().clear(),
            Cmd::Target(..) | Cmd::Numbers(_) | Cmd::Draw(_) if stopped || self.cfg.offscreen => {}
            Cmd::Target(m, label, travel) => {
                let below = self.card_window();
                let _ = self.overlay.borrow_mut().target(&self.gfx, m, &label, travel, below);
            }
            Cmd::Numbers(n) => {
                let below = self.card_window();
                let _ = self.overlay.borrow_mut().numbers(&self.gfx, &n, below);
            }
            Cmd::Draw(s) => {
                let below = self.card_window();
                let _ = self.overlay.borrow_mut().draw(&self.gfx, s, below);
            }
            Cmd::Quit => {
                self.quitting.set(true);
                unsafe {
                    let _ = EndMenu();
                    PostQuitMessage(0);
                }
            }
        }
        self.sync();
    }

    fn theme_changed(&self) {
        let t = theme();
        if self.theme.replace(t) != t {
            if let Some(b) = self.bar.get() {
                b.restyle(self);
            }
            if let Some(h) = self.card_window() {
                redraw(h);
            }
        }
    }

    fn hub(&self, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<isize> {
        match msg {
            WAKE => {
                while let Ok(c) = self.rx.try_recv() {
                    self.handle(c);
                }
            }
            WM_HOTKEY => self.hotkey_pressed(Instant::now()),
            WM_TIMER if wp.0 == T_POLL => self.sync(),
            FRAME => {
                self.pacer.shared.waiting.store(false, Ordering::SeqCst);
                let below = self.card_window();
                self.overlay.borrow_mut().tick(&self.gfx, below);
                // Oynarken durumu T_POLL yoklar; her karede yoklamak gereksiz.
                if !self.overlay.borrow().moving() {
                    self.sync();
                }
            }
            TRAY => tepsi::clicked(self, lp.0 as u32 & 0xFFFF),
            WEB_IPC => {
                if let Some(b) = self.bar.get() {
                    b.drain_ipc(self);
                }
            }
            WM_ENTERIDLE | WM_MENUSELECT => {
                self.tray.menu_seen(msg, lp);
                return None;
            }
            WM_SETTINGCHANGE | WM_THEMECHANGED => {
                self.theme_changed();
                return None;
            }
            WM_DPICHANGED | WM_DISPLAYCHANGE if self.cfg.tray => self.tray.update(self),
            m if m != 0 && m == self.taskbar_created => {
                if self.cfg.tray {
                    self.tray.restart(self);
                }
            }
            _ => return None,
        }
        Some(0)
    }
}

unsafe extern "system" fn hub_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    guarded(hwnd, msg, wp, lp, |a| if same(a.hub.get(), hwnd) { a.hub(msg, wp, lp) } else { None })
}
unsafe extern "system" fn layer_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    DefWindowProcW(hwnd, msg, wp, lp)
}

/// Arayuz istenmeden biterse Durdur dugmesi ve onay kalmaz: ajan da durur.
struct StopOnLoss {
    stop: StopToken,
    armed: bool,
}
impl Drop for StopOnLoss {
    fn drop(&mut self) {
        if self.armed {
            self.stop.stop();
        }
    }
}

pub(crate) fn run(p: Parts, ready: mpsc::SyncSender<Result<isize>>) {
    let mut failsafe = StopOnLoss { stop: p.stop.clone(), armed: false };
    let old = unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let built = if old.0.is_null() {
        Err(Error::Unsupported("Windows 10 1703 veya üstü gerekli".into()))
    } else {
        App::build(p)
    };
    match built {
        Err(e) => {
            let _ = ready.send(Err(e));
        }
        Ok(app) => {
            failsafe.armed = true;
            let _ = ready.send(Ok(app.hub.get().0 as isize));
            let mut m = MSG::default();
            unsafe {
                while GetMessageW(&mut m, None, 0, 0).0 > 0 {
                    let _ = TranslateMessage(&m);
                    DispatchMessageW(&m);
                }
            }
            failsafe.armed = !app.quitting.get();
            app.finish_card(false);
            app.tray.remove(&app);
            if let Some(b) = app.bar.get() {
                unsafe {
                    let _ = DestroyWindow(b.hwnd);
                }
            }
            unsafe {
                let _ = UnregisterHotKey(app.hub.get(), HOTKEY);
                let _ = DestroyWindow(app.hub.get());
            }
        }
    }
    APP.with(|a| a.borrow_mut().take());
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn imleci_kim_tasidi() {
        assert!(moved_by_agent(false, Origin::Injected, true));
        assert!(moved_by_agent(true, Origin::Unknown, false), "pencere acilisindaki yapay hareket aklamaz");
        assert!(!moved_by_agent(true, Origin::User, true));
        assert!(!moved_by_agent(false, Origin::User, false));
    }
    #[test]
    fn yetki_artisi_fiziksel_ister() {
        use Mode::*;
        for (now, want, ok) in [
            (DryRun, Guide, false),
            (Guide, Background, false),
            (Background, Drive, false),
            (Drive, Background, true),
            (Drive, DryRun, true),
            (Guide, Guide, true),
        ] {
            assert_eq!(mode_allowed(now, want, false), ok, "{now:?} -> {want:?}");
            assert!(mode_allowed(now, want, true));
        }
    }
}
