//! WH_KEYBOARD_LL + WH_MOUSE_LL kancalari: tek parcacik, mesaj dongusu, hicbir olay yutulmaz.
//! Freefall `win/monitor.rs` + `hooks.rs` ve DeskDive `win32/input.rs` fikirlerinden uyarlandi
//! (MIT, Freefall contributors / DeskDive contributors).
use crate::canli::{Liveness, Probe};
use crate::dpi::PhysicalPixels;
use crate::nobet::{Decision, Event, GuardConfig, GuardLogic};
use crate::os_err;
use ortak::{Error, Result, StopToken, EVENT_TAG};
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Ajan girdi kullanirken veya duraklamisken yoklama araligi.
const FAST_MS: u32 = 30;
/// Bosta yalniz kanca sagligi icin seyrek yoklama.
const IDLE_MS: u32 = 500;
const PING: u32 = WM_APP + 1;
const WAKE: u32 = WM_APP + 2;
/// `set_active(true)` sirasinda kullanicinin birakmasi icin taninan sure (or. onaya basan tik).
const HOLD_GRACE: Duration = Duration::from_millis(300);
/// Ajanin girdisini baska anlama sokan tuslar: fare dugmeleri ve degistiriciler.
const HOLDABLE: [VIRTUAL_KEY; 10] = [
    VK_LBUTTON, VK_RBUTTON, VK_MBUTTON, VK_XBUTTON1, VK_XBUTTON2, VK_SHIFT, VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN,
];
const ESC: u8 = VK_ESCAPE.0 as u8;
/// AltGr'yi gonderen Windows, onundan bu tarama koduyla uydurma bir sol Ctrl uretir; etiketimizi tasimaz.
const UYDURMA_CTRL: u32 = 0x21D;

/// Ajanin son Esc gonderimi: 32. bit "var", alt 32 bit GetTickCount. Klavye kancasi oluyken
/// Esc yoklamasi kendi tusumuzu kullanicininkinden bununla ayirir.
static OWN_ESC: AtomicU64 = AtomicU64::new(0);
pub(crate) fn mark_own_esc() {
    OWN_ESC.store((1 << 32) | u64::from(unsafe { GetTickCount() }), Ordering::SeqCst);
}

type Pings = Arc<Mutex<Vec<mpsc::SyncSender<()>>>>;

/// Fiziksel basisin turu. Gizlilik icin baska tuslarin kodu verilmez.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhysicalKind {
    /// Sol tik, fiziksel piksel.
    Click { x: i32, y: i32 },
    Enter,
    Space,
    Escape,
    /// Baska tus veya fare dugmesi.
    Other,
}

/// Baska programin uretemeyecegi (INJECTED bayragi olmayan) son basis.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PhysicalInput {
    pub kind: PhysicalKind,
    pub at: Instant,
    /// Olayin Windows zamani; pencere tarafinda GetMessageTime ile eslesir.
    pub tick: u32,
    /// Her basista artar; tus otomatik yinelemesi yeni basis sayilmaz.
    pub seq: u64,
}

/// Sag Ctrl kisayolu icin gereken en az bilgi; hangi tusa basildigi soylenmez.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SagCtrlOlay {
    Bas,
    Birak,
    Esc,
    /// Baska tus, fare dugmesi ya da tekerlek.
    Baska,
}
type SagDinleyen = Box<dyn Fn(SagCtrlOlay) + Send>;
#[derive(Default)]
struct Kayit {
    son: Mutex<Option<PhysicalInput>>,
    sag: Mutex<Option<SagDinleyen>>,
    sol_ctrl: AtomicBool,
}
impl std::fmt::Debug for Kayit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.son.fmt(f)
    }
}

/// Son fiziksel basisi okumak icin kopyalanabilir tutamac.
#[derive(Debug, Clone, Default)]
pub struct PhysicalLog(Arc<Kayit>);
impl PhysicalLog {
    pub fn last(&self) -> Option<PhysicalInput> {
        *self.0.son.lock().unwrap_or_else(|e| e.into_inner())
    }
    /// Fiziksel sag Ctrl olaylari. Kanca parcaciginda cagrilir: hemen donmeli. None: birakir.
    pub fn sag_ctrl_dinle(&self, f: Option<SagDinleyen>) {
        *self.0.sag.lock().unwrap_or_else(|e| e.into_inner()) = f;
    }
    /// Kullanici sol Ctrl'yi kendisi mi tutuyor; ajanin gonderdigi Ctrl sayilmaz.
    pub fn sol_ctrl(&self) -> bool {
        self.0.sol_ctrl.load(Ordering::SeqCst) && key_down(VK_LCONTROL.0 as u8)
    }
    fn sag(&self, o: SagCtrlOlay) {
        if let Some(f) = &*self.0.sag.lock().unwrap_or_else(|e| e.into_inner()) {
            f(o);
        }
    }
    /// `since` anindan sonraki son basis.
    pub fn since(&self, since: Instant) -> Option<PhysicalInput> {
        self.last().filter(|p| p.at > since)
    }
    fn put(&self, kind: PhysicalKind, tick: u32) {
        let mut last = self.0.son.lock().unwrap_or_else(|e| e.into_inner());
        let seq = last.map_or(1, |p| p.seq + 1);
        *last = Some(PhysicalInput { kind, at: Instant::now(), tick, seq });
    }
}

/// Kullanici nobeti. Birakilinca kancalar kalkar ve parcacik beklenir.
#[derive(Debug)]
pub struct Guard {
    thread: Option<JoinHandle<()>>,
    tid: u32,
    quit: Arc<AtomicBool>,
    active: Arc<AtomicBool>,
    entry: Arc<AtomicBool>,
    pings: Pings,
    token: StopToken,
    log: PhysicalLog,
}

impl Guard {
    pub fn start(token: StopToken) -> Result<Guard> {
        Self::start_with(token, GuardConfig::default())
    }

    pub fn start_with(token: StopToken, cfg: GuardConfig) -> Result<Guard> {
        let quit = Arc::new(AtomicBool::new(false));
        let active = Arc::new(AtomicBool::new(false));
        let entry = Arc::new(AtomicBool::new(false));
        let pings = Pings::default();
        let log = PhysicalLog::default();
        let (tx, rx) = mpsc::sync_channel(1);
        let state = State {
            logic: GuardLogic::new(cfg),
            token: token.clone(),
            active: active.clone(),
            log: log.clone(),
            epoch: Instant::now(),
            entry: entry.clone(),
            live: Liveness::new(0, false),
            down: [0; 4],
        };
        let failsafe = StopOnLoss { token: token.clone(), quit: quit.clone() };
        let replies = pings.clone();
        let thread = std::thread::Builder::new()
            .name("giris-kanca".into())
            .spawn(move || run(state, failsafe, replies, tx))
            .map_err(|e| Error::Os(e.to_string()))?;
        let mut guard = Guard { thread: Some(thread), tid: 0, quit, active, entry, pings, token, log };
        match rx.recv() {
            Ok(Ok(tid)) => guard.tid = tid,
            Ok(Err(e)) => return Err(e),
            Err(_) => return Err(Error::Os("kanca parcacigi baslamadi".into())),
        }
        Ok(guard)
    }

    /// true iken kullanicinin dokunmasi duraklatir. Iki kez Esc her zaman durdurur.
    /// Acilirken kullanici bir dugme veya degistirici tutuyorsa en cok 300 ms birakmasini bekler;
    /// birakmazsa jeton, bu cagri donmeden duraklatilir.
    pub fn set_active(&self, on: bool) {
        if self.active.swap(on, Ordering::SeqCst) == on {
            return;
        }
        self.post(WAKE);
        if on && still_held(HOLD_GRACE, || HOLDABLE.iter().any(|k| key_down(k.0 as u8))) {
            self.token.pause();
            self.entry.store(true, Ordering::SeqCst);
            self.post(WAKE);
        }
    }
    fn post(&self, msg: u32) -> bool {
        unsafe { PostThreadMessageW(self.tid, msg, WPARAM(0), LPARAM(0)) }.is_ok()
    }
    pub fn is_active(&self) -> bool {
        self.active.load(Ordering::SeqCst)
    }
    pub fn physical(&self) -> PhysicalLog {
        self.log.clone()
    }

    /// Kanca parcacigi yanit veriyor mu; gidis donus suresi. Yanit yoksa None.
    pub fn ping(&self, timeout: Duration) -> Option<Duration> {
        let (tx, rx) = mpsc::sync_channel::<()>(1);
        let start = Instant::now();
        self.pings.lock().unwrap_or_else(|e| e.into_inner()).push(tx);
        if !self.post(PING) {
            return None;
        }
        rx.recv_timeout(timeout).ok().map(|_| start.elapsed())
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        self.quit.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            if self.tid != 0 {
                // Gonderilemezse parcacik bayragi en gec bir sonraki zamanlayicida gorur.
                self.post(WM_QUIT);
            }
            let _ = t.join();
        }
    }
}

/// Parcacik istenmeden biterse (panik dahil) Esc artik gorulemez: her sey durur.
struct StopOnLoss {
    token: StopToken,
    quit: Arc<AtomicBool>,
}
impl Drop for StopOnLoss {
    fn drop(&mut self) {
        if !self.quit.load(Ordering::SeqCst) {
            self.token.stop();
        }
    }
}

fn key_down(vk: u8) -> bool {
    let down = |k: VIRTUAL_KEY| unsafe { GetAsyncKeyState(i32::from(k.0)) } < 0;
    // Kanca mantiksal, GetAsyncKeyState fiziksel dugmeyi soyler; dugmeler degistirilmisse
    // ikisi ayrisir. Sol/sag icin herhangi birinin basili olmasi yeter.
    if vk <= 2 { down(VK_LBUTTON) || down(VK_RBUTTON) } else { down(VIRTUAL_KEY(u16::from(vk))) }
}

/// Sure doldugunda hala basili mi.
fn still_held(grace: Duration, held: impl Fn() -> bool) -> bool {
    let end = Instant::now() + grace;
    while held() {
        if Instant::now() >= end {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    false
}

static LAST_PAUSE: Mutex<String> = Mutex::new(String::new());

/// Son duraklamanin teshisi: olay turu ve kaynagi. Hangi tusa basildigi kaydedilmez.
pub fn pause_cause() -> String {
    LAST_PAUSE.lock().unwrap_or_else(|e| e.into_inner()).clone()
}
fn note_pause(e: Event, injected: bool, extra: usize) {
    let kind = match e {
        Event::Move(..) => "fare hareketi",
        Event::Scroll => "fare tekerlegi",
        Event::Down(1..=6) => "fare dugmesi",
        _ => "klavye",
    };
    let source = if injected { "baska bir program" } else { "fiziksel aygit" };
    *LAST_PAUSE.lock().unwrap_or_else(|e| e.into_inner()) = format!("{kind}, kaynak: {source}, etiket {extra:#x}");
}

struct State {
    logic: GuardLogic,
    token: StopToken,
    active: Arc<AtomicBool>,
    log: PhysicalLog,
    epoch: Instant,
    /// `set_active(true)` aninda kullanici bir sey tutuyordu.
    entry: Arc<AtomicBool>,
    live: Liveness,
    /// Fiziksel olarak basili tuslar; yalniz otomatik yinelemeyi ayirmak icin.
    down: [u64; 4],
}

impl State {
    fn now(&self) -> u64 {
        self.epoch.elapsed().as_millis() as u64
    }

    fn feed(&mut self, e: Event, extra: usize, injected: bool, tick: u32, pt: (i32, i32)) {
        let (mouse, esc) = match e {
            Event::Down(vk) => (vk <= 6, (vk == ESC).then_some(true)),
            Event::Up(vk) => (vk <= 6, (vk == ESC).then_some(false)),
            _ => (true, None),
        };
        self.live.event(mouse, tick, unsafe { GetTickCount() });
        if let Some(down) = esc {
            self.live.esc(down);
        }
        // Surucunun ayni etiketi tasiyan gercek girdisi bizim sayilmaz.
        let ours = injected && extra == EVENT_TAG;
        if let (true, false, Event::Move(x, y)) = (injected, ours, e) {
            // Imleci ortalayan oyun ya da kaplama; uzaktan baglanan kullanicinin tiki ve tusu yine sayilir.
            self.logic.imlec(x, y);
        } else if self.observe(e, ours) {
            note_pause(e, injected, extra);
        }
        if ours || injected {
            return;
        }
        if let Event::Down(vk) | Event::Up(vk) = e {
            if vk == VK_LCONTROL.0 as u8 {
                self.log.0.sol_ctrl.store(matches!(e, Event::Down(_)), Ordering::SeqCst);
            }
        }
        match e {
            Event::Down(vk) => {
                let (word, bit) = (vk as usize / 64, 1u64 << (vk % 64));
                // Fare dugmesi kendini yinelemez; kacan birakma tiklamayi gizlemesin.
                let repeat = self.down[word] & bit != 0 && vk > 6;
                self.down[word] |= bit;
                if !repeat {
                    self.log.put(kind(vk, pt), tick);
                    self.log.sag(match VIRTUAL_KEY(u16::from(vk)) {
                        VK_RCONTROL => SagCtrlOlay::Bas,
                        VK_ESCAPE => SagCtrlOlay::Esc,
                        _ => SagCtrlOlay::Baska,
                    });
                }
            }
            Event::Up(vk) => {
                self.down[vk as usize / 64] &= !(1 << (vk % 64));
                if vk == VK_RCONTROL.0 as u8 {
                    self.log.sag(SagCtrlOlay::Birak);
                }
            }
            Event::Scroll => self.log.sag(SagCtrlOlay::Baska),
            _ => {}
        }
    }

    /// true: bu olay ajani duraklatti.
    fn observe(&mut self, e: Event, ours: bool) -> bool {
        let now = self.now();
        let active = self.active.load(Ordering::SeqCst);
        if e == Event::Down(ESC) && !ours && (active || self.logic.is_paused()) {
            // Duraklamadan once: bekleyen is, duraklamayi gorup kisa dokunus sanmasin.
            self.token.esc_basildi();
        }
        match self.logic.observe(e, ours, active, now) {
            Decision::Stop => self.token.stop(),
            Decision::Pause => {
                self.token.pause();
                return true;
            }
            Decision::Nothing => {}
        }
        false
    }

    /// Kancanin kacirdigi Esc'yi isler. true: kancalar yeniden kurulmali.
    fn poll(&mut self, p: Probe) -> bool {
        let h = self.live.poll(p);
        if h.esc_pressed {
            self.observe(Event::Down(ESC), false);
        }
        if h.esc_released {
            self.observe(Event::Up(ESC), false);
        }
        h.reinstall
    }

    fn period(&self) -> u32 {
        if self.active.load(Ordering::SeqCst) || self.logic.is_paused() { FAST_MS } else { IDLE_MS }
    }

    fn tick(&mut self, down: impl Fn(u8) -> bool) {
        // Kilit ekraninda birakilan Ctrl'nin birakisi kancaya gelmez.
        if !down(VK_LCONTROL.0 as u8) {
            self.log.0.sol_ctrl.store(false, Ordering::SeqCst);
        }
        if self.entry.swap(false, Ordering::SeqCst) {
            let held = HOLDABLE.iter().map(|k| k.0 as u8).filter(|&vk| down(vk));
            self.logic.pause_held(held, self.now());
        }
        if self.logic.tick(self.now(), &down) {
            self.token.clear_pause();
        }
        for (i, word) in self.down.iter_mut().enumerate() {
            let mut left = *word;
            while left != 0 {
                let bit = left.trailing_zeros();
                left &= left - 1;
                if !down((i as u32 * 64 + bit) as u8) {
                    *word &= !(1 << bit);
                }
            }
        }
    }
}

fn kind(vk: u8, (x, y): (i32, i32)) -> PhysicalKind {
    match VIRTUAL_KEY(u16::from(vk)) {
        VK_LBUTTON => PhysicalKind::Click { x, y },
        VK_RETURN => PhysicalKind::Enter,
        VK_SPACE => PhysicalKind::Space,
        VK_ESCAPE => PhysicalKind::Escape,
        _ => PhysicalKind::Other,
    }
}

// LL kancalar, kuran parcacikta calisir; kilit gerekmez.
thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}
fn with_state(f: impl FnOnce(&mut State)) {
    STATE.with(|s| {
        if let Ok(mut s) = s.try_borrow_mut() {
            if let Some(s) = s.as_mut() {
                f(s);
            }
        }
    });
}

unsafe extern "system" fn key_hook(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let k = &*(lp.0 as *const KBDLLHOOKSTRUCT);
        if k.scanCode == UYDURMA_CTRL {
            return CallNextHookEx(None, code, wp, lp);
        }
        let vk = k.vkCode as u8;
        let e = if k.flags.contains(LLKHF_UP) { Event::Up(vk) } else { Event::Down(vk) };
        let injected = (k.flags & (LLKHF_INJECTED | LLKHF_LOWER_IL_INJECTED)).0 != 0;
        with_state(|s| s.feed(e, k.dwExtraInfo, injected, k.time, (0, 0)));
    }
    CallNextHookEx(None, code, wp, lp)
}

unsafe extern "system" fn mouse_hook(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let m = &*(lp.0 as *const MSLLHOOKSTRUCT);
        if let Some(e) = mouse_event(wp.0 as u32, m) {
            let injected = m.flags & (LLMHF_INJECTED | LLMHF_LOWER_IL_INJECTED) != 0;
            // Kanca, imlec oynamadan once cagrilir.
            let mut once = POINT::default();
            let once = (matches!(e, Event::Move(..)) && !injected && GetCursorPos(&mut once).is_ok()).then_some(once);
            with_state(|s| {
                if let Some(p) = once {
                    s.logic.imlec(p.x, p.y);
                }
                s.feed(e, m.dwExtraInfo, injected, m.time, (m.pt.x, m.pt.y));
            });
        }
    }
    CallNextHookEx(None, code, wp, lp)
}

fn mouse_event(msg: u32, m: &MSLLHOOKSTRUCT) -> Option<Event> {
    let x = if (m.mouseData >> 16) as u16 == 2 { VK_XBUTTON2 } else { VK_XBUTTON1 };
    let vk = |k: VIRTUAL_KEY| k.0 as u8;
    Some(match msg {
        WM_MOUSEMOVE => Event::Move(m.pt.x, m.pt.y),
        WM_LBUTTONDOWN => Event::Down(vk(VK_LBUTTON)),
        WM_LBUTTONUP => Event::Up(vk(VK_LBUTTON)),
        WM_RBUTTONDOWN => Event::Down(vk(VK_RBUTTON)),
        WM_RBUTTONUP => Event::Up(vk(VK_RBUTTON)),
        WM_MBUTTONDOWN => Event::Down(vk(VK_MBUTTON)),
        WM_MBUTTONUP => Event::Up(vk(VK_MBUTTON)),
        WM_XBUTTONDOWN => Event::Down(vk(x)),
        WM_XBUTTONUP => Event::Up(vk(x)),
        WM_MOUSEWHEEL | WM_MOUSEHWHEEL => Event::Scroll,
        _ => return None,
    })
}

struct Hooks([HHOOK; 2]);
impl Hooks {
    fn install() -> Result<Self> {
        unsafe {
            let module = GetModuleHandleW(None).map_err(|e| os_err("GetModuleHandleW", e))?;
            let key = SetWindowsHookExW(WH_KEYBOARD_LL, Some(key_hook), module, 0)
                .map_err(|e| os_err("klavye kancasi", e))?;
            match SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook), module, 0) {
                Ok(mouse) => Ok(Self([key, mouse])),
                Err(e) => {
                    let _ = UnhookWindowsHookEx(key);
                    Err(os_err("fare kancasi", e))
                }
            }
        }
    }
}
impl Drop for Hooks {
    fn drop(&mut self) {
        for h in self.0 {
            unsafe { let _ = UnhookWindowsHookEx(h); }
        }
    }
}

fn probe() -> Probe {
    unsafe {
        let mut i = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
        let last_input = GetLastInputInfo(&mut i).as_bool().then_some(i.dwTime);
        let mut pt = POINT::default();
        let cursor = GetCursorPos(&mut pt).is_ok().then_some((pt.x, pt.y));
        let esc = GetAsyncKeyState(i32::from(VK_ESCAPE.0));
        // Esc'den SONRA okunur: gorulen kendi basisimizin isareti mutlaka yazilmistir.
        let own = OWN_ESC.load(Ordering::SeqCst);
        Probe {
            now: GetTickCount(),
            last_input,
            cursor,
            esc_down: esc < 0,
            esc_since: esc & 1 != 0,
            own_esc: (own != 0).then_some(own as u32),
        }
    }
}

fn run(mut state: State, failsafe: StopOnLoss, pings: Pings, ready: mpsc::SyncSender<Result<u32>>) {
    let setup = || -> Result<(PhysicalPixels, Hooks, usize)> {
        let px = PhysicalPixels::enter()?;
        unsafe {
            // Mesaj kuyrugu, tid disari verilmeden once olussun.
            let _ = PeekMessageW(&mut MSG::default(), None, 0, 0, PM_NOREMOVE);
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
            let hooks = Hooks::install()?;
            let timer = SetTimer(None, 0, IDLE_MS, None);
            if timer == 0 {
                return Err(crate::last_err("SetTimer"));
            }
            Ok((px, hooks, timer))
        }
    };
    let (_px, mut hooks, mut timer) = match setup() {
        Ok(v) => v,
        Err(e) => {
            // Baslatma hatasi cagirana doner; kayip sayilip durdurulmaz.
            failsafe.quit.store(true, Ordering::SeqCst);
            let _ = ready.send(Err(e));
            return;
        }
    };
    // Ilk okuma, nobetten onceki Esc basisini (dusuk bit) de temizler.
    let first = probe();
    state.live = Liveness::new(first.now, first.esc_down);
    let mut period = IDLE_MS;
    STATE.with(|s| *s.borrow_mut() = Some(state));
    let _ = ready.send(Ok(unsafe { GetCurrentThreadId() }));

    let mut msg = MSG::default();
    loop {
        // 0: WM_QUIT, -1: hata. Ikisi de donguyu bitirir; istenmediyse failsafe durdurur.
        if unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 <= 0 || failsafe.quit.load(Ordering::SeqCst) {
            return;
        }
        match msg.message {
            WM_TIMER | WAKE => {
                let p = probe();
                let (mut reinstall, mut want) = (false, period);
                with_state(|s| {
                    reinstall = s.poll(p);
                    s.tick(key_down);
                    want = s.period();
                });
                if reinstall {
                    // Once yenisi: arada hic kancasiz kalinmaz.
                    match Hooks::install() {
                        Ok(new) => drop(std::mem::replace(&mut hooks, new)),
                        Err(_) => return,
                    }
                }
                if want != period {
                    // Ayni kimlik: var olan zamanlayicinin yerine gecer.
                    timer = unsafe { SetTimer(None, timer, want, None) };
                    if timer == 0 {
                        return;
                    }
                    period = want;
                }
            }
            PING => {
                for tx in pings.lock().unwrap_or_else(|e| e.into_inner()).drain(..) {
                    let _ = tx.try_send(());
                }
            }
            _ => unsafe { DispatchMessageW(&msg); },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(active: bool) -> State {
        State {
            logic: GuardLogic::new(GuardConfig::default()),
            token: StopToken::new(),
            active: Arc::new(AtomicBool::new(active)),
            log: PhysicalLog::default(),
            epoch: Instant::now(),
            entry: Arc::default(),
            live: Liveness::new(0, false),
            down: [0; 4],
        }
    }

    // Kancalar gercekten kurulur ama girdi gonderilmez.
    #[test]
    fn baslar_yanit_verir_ve_birakilinca_biter() {
        let token = StopToken::new();
        let g = Guard::start(token.clone()).unwrap();
        assert!(g.ping(Duration::from_secs(2)).is_some());
        drop(g);
        assert_ne!(token.state(), ortak::GuardState::Stopped, "istenen kapanis durdurma degildir");
    }

    #[test]
    fn parcacik_beklenmedik_biterse_durur() {
        let token = StopToken::new();
        let mut g = Guard::start(token.clone()).unwrap();
        unsafe { PostThreadMessageW(g.tid, WM_QUIT, WPARAM(0), LPARAM(0)).unwrap() };
        g.thread.take().unwrap().join().unwrap();
        assert_eq!(token.check(), Err(Error::Stopped));
    }

    #[test]
    fn sag_ctrl_yalniz_fiziksel_bildirilir() {
        let mut s = state(false);
        let gelen = Arc::new(Mutex::new(Vec::new()));
        let g = gelen.clone();
        s.log.sag_ctrl_dinle(Some(Box::new(move |o| g.lock().unwrap().push(o))));
        let sag = VK_RCONTROL.0 as u8;
        s.feed(Event::Down(sag), 0, true, 1, (0, 0));
        s.feed(Event::Up(sag), 0, true, 1, (0, 0));
        assert!(gelen.lock().unwrap().is_empty(), "baska program dinlemeyi baslatamaz");
        for e in [Event::Down(sag), Event::Down(sag), Event::Down(0x43), Event::Scroll, Event::Move(5, 5), Event::Up(sag), Event::Down(ESC)] {
            s.feed(e, 0, false, 2, (0, 0));
        }
        use SagCtrlOlay::*;
        assert_eq!(*gelen.lock().unwrap(), [Bas, Baska, Baska, Birak, Esc]);
    }

    #[test]
    fn fiziksel_kayit_yalniz_gercek_basisi_alir() {
        let mut s = state(false);
        let log = s.log.clone();
        s.feed(Event::Down(0x0D), EVENT_TAG, true, 1, (0, 0));
        s.feed(Event::Down(0x0D), 0, true, 2, (0, 0));
        assert_eq!(log.last(), None, "enjekte girdi onay sayilmaz");
        s.feed(Event::Down(0x0D), 0, false, 3, (0, 0));
        s.feed(Event::Down(0x0D), 0, false, 4, (0, 0));
        let p = log.last().unwrap();
        assert_eq!((p.kind, p.tick, p.seq), (PhysicalKind::Enter, 3, 1), "yineleme yeni basis degil");
        s.feed(Event::Down(1), 0, false, 9, (-5, 7));
        assert_eq!(log.last().unwrap().kind, PhysicalKind::Click { x: -5, y: 7 });
        assert!(log.since(Instant::now()).is_none());
    }

    #[test]
    fn karar_jetona_yansir() {
        let mut s = state(true);
        s.feed(Event::Down(0x41), EVENT_TAG, true, 0, (0, 0));
        assert!(s.token.check().is_ok());
        s.feed(Event::Down(0x41), 0, false, 0, (0, 0));
        assert_eq!(s.token.check(), Err(Error::Paused));
        for e in [Event::Down(0x1B), Event::Up(0x1B), Event::Down(0x1B)] {
            s.feed(e, 0, false, 0, (0, 0));
        }
        assert_eq!(s.token.check(), Err(Error::Stopped));
    }

    #[test]
    fn baska_programin_imlec_cekmesi_duraklatmaz_tusu_duraklatir() {
        let mut s = state(true);
        for i in 0..50 {
            s.feed(Event::Move(if i % 2 == 0 { 0 } else { 900 }, 400), 0, true, i, (0, 0));
        }
        assert!(s.token.check().is_ok());
        s.feed(Event::Down(1), 0, true, 60, (0, 0));
        assert_eq!(s.token.check(), Err(Error::Paused), "uzaktan baglanan kullanici");
        let mut s = state(true);
        s.feed(Event::Move(0, 0), 0, false, 1, (0, 0));
        s.feed(Event::Move(900, 0), 0, false, 2, (0, 0));
        assert_eq!(s.token.check(), Err(Error::Paused), "gercek fare yine duraklatir");
    }

    #[test]
    fn esc_is_surerken_ya_da_duraklamisken_sayilir() {
        let mut s = state(false);
        s.feed(Event::Down(ESC), 0, false, 1, (0, 0));
        assert_eq!(s.token.esc_sayisi(), 0, "bostaki Esc isle ilgili degil");
        let mut s = state(true);
        s.feed(Event::Down(ESC), EVENT_TAG, true, 1, (0, 0));
        assert_eq!(s.token.esc_sayisi(), 0, "Ajan'in kendi Esc'si");
        s.feed(Event::Down(0x41), 0, false, 2, (0, 0));
        s.active.store(false, Ordering::SeqCst);
        s.feed(Event::Down(ESC), 0, false, 3, (0, 0));
        assert_eq!((s.token.esc_sayisi(), s.token.state()), (1, ortak::GuardState::Paused));
    }

    #[test]
    fn etiketli_ama_enjekte_olmayan_esc_kullanicinindir() {
        let mut s = state(false);
        for e in [Event::Down(ESC), Event::Up(ESC), Event::Down(ESC)] {
            s.feed(e, EVENT_TAG, false, 0, (0, 0));
        }
        assert_eq!(s.token.check(), Err(Error::Stopped));
    }

    #[test]
    fn klavye_kancasi_oluyken_iki_esc_durdurur() {
        let probe = |now, esc_down| Probe { now, esc_down, ..Default::default() };
        let mut s = state(true);
        for (now, down) in [(30, true), (60, false), (90, false), (120, true)] {
            s.feed(Event::Move(now as i32, 0), EVENT_TAG, true, now, (0, 0)); // fare kancasi canli
            s.poll(probe(now, down));
        }
        assert_eq!(s.token.check(), Err(Error::Stopped));
        // Ajanin kendi Esc'leri durdurmaz, duraklatmaz.
        let mut s = state(true);
        for now in [30, 60, 90, 120] {
            s.poll(Probe { own_esc: Some(now - 5), ..probe(now, now % 60 == 30) });
        }
        assert!(s.token.check().is_ok());
    }

    #[test]
    fn baslarken_tutma_suresi_ve_duraklama() {
        let long = Duration::from_secs(5);
        assert!(!still_held(long, || false));
        let n = std::cell::Cell::new(0);
        assert!(!still_held(long, || { n.set(n.get() + 1); n.get() < 3 }), "birakti");
        assert!(still_held(Duration::ZERO, || true));
        let mut s = state(true);
        s.entry.store(true, Ordering::SeqCst);
        s.tick(|vk| vk == 1);
        s.active.store(false, Ordering::SeqCst);
        assert!(s.logic.is_paused() && s.period() == FAST_MS);
    }

    #[test]
    fn bosta_seyrek_yoklanir_ve_yabanci_ping_zararsizdir() {
        assert_eq!(state(false).period(), IDLE_MS);
        let g = Guard::start(StopToken::new()).unwrap();
        unsafe { PostThreadMessageW(g.tid, PING, WPARAM(7), LPARAM(0xDEAD)).unwrap() };
        assert!(g.ping(Duration::from_secs(2)).is_some());
        g.set_active(true);
        assert!(g.is_active() && g.ping(Duration::from_secs(2)).is_some());
    }
}
