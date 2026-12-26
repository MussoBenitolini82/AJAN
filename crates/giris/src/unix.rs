//! macOS / Unix ekran yakalama, girdi gonderimi ve kullanici nobeti.
//! Windows'taki `GdiScreen`, `SendInputDevice` ve `Guard` ile birebir ayni genel arayuzu saglar.
use ortak::{
    Button, Error, Frame, GuardState, Input, Rect, Result, Screen, StopToken, Target, WindowInfo,
};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const JPEG_QUALITY: u8 = 75;

// ---------------------------------------------------------------------------
// Ekran yakalama (macOS CoreGraphics + screencapture)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, Default)]
pub struct GdiScreen;

impl GdiScreen {
    pub fn new() -> Self {
        Self
    }
}

#[cfg(target_os = "macos")]
mod cg {
    use ortak::Rect;

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct CGPoint {
        x: f64,
        y: f64,
    }
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct CGSize {
        width: f64,
        height: f64,
    }
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct CGRect {
        origin: CGPoint,
        size: CGSize,
    }

    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGGetActiveDisplayList(
            max_displays: u32,
            active_displays: *mut u32,
            display_count: *mut u32,
        ) -> i32;
        fn CGDisplayBounds(display: u32) -> CGRect;
    }

    pub(super) fn monitors() -> Vec<Rect> {
        let mut ids = [0u32; 16];
        let mut count = 0u32;
        let err = unsafe { CGGetActiveDisplayList(16, ids.as_mut_ptr(), &mut count) };
        if err != 0 || count == 0 {
            return vec![Rect { x: 0, y: 0, w: 1920, h: 1080 }];
        }
        ids[..count as usize]
            .iter()
            .map(|&id| {
                let r = unsafe { CGDisplayBounds(id) };
                Rect {
                    x: r.origin.x as i32,
                    y: r.origin.y as i32,
                    w: r.size.width as i32,
                    h: r.size.height as i32,
                }
            })
            .collect()
    }
}

fn fnv1a(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// JPEG SOF0/SOF2 basligindan (genislik, yukseklik) okur.
fn jpeg_boyut(veri: &[u8]) -> Option<(u32, u32)> {
    let mut i = 2;
    while i + 9 < veri.len() {
        if veri[i] != 0xFF {
            i += 1;
            continue;
        }
        let marker = veri[i + 1];
        if marker == 0xFF {
            i += 1;
            continue;
        }
        if matches!(marker, 0xC0 | 0xC1 | 0xC2) {
            let h = u16::from_be_bytes([veri[i + 5], veri[i + 6]]) as u32;
            let w = u16::from_be_bytes([veri[i + 7], veri[i + 8]]) as u32;
            return Some((w, h));
        }
        if marker == 0xD8 || marker == 0xD9 || marker == 0x01 || (0xD0..=0xD7).contains(&marker) {
            i += 2;
            continue;
        }
        if i + 4 > veri.len() {
            break;
        }
        let len = u16::from_be_bytes([veri[i + 2], veri[i + 3]]) as usize;
        if len < 2 {
            break;
        }
        i += 2 + len;
    }
    None
}

impl Screen for GdiScreen {
    fn capture(&self, target: &Target, max_edge: u32) -> Result<Frame> {
        if max_edge == 0 {
            return Err(Error::Unsupported("max_edge 0 olamaz".into()));
        }
        #[cfg(target_os = "macos")]
        {
            static SIRA: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let sira = SIRA.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let tmp = std::env::temp_dir().join(format!("ajan_cap_{}_{sira}.jpg", std::process::id()));
            let mut cmd = std::process::Command::new("screencapture");
            cmd.arg("-x").arg("-t").arg("jpg");
            let region = match target {
                Target::Monitor(idx) => {
                    let mons = cg::monitors();
                    let r = *mons
                        .get(*idx as usize)
                        .ok_or_else(|| Error::NotFound(format!("monitor {idx}")))?;
                    cmd.arg("-D").arg((idx + 1).to_string());
                    r
                }
                Target::Window(w) => {
                    cmd.arg("-l").arg(w.hwnd.to_string());
                    w.rect
                }
            };
            cmd.arg(&tmp);
            let st = cmd.status().map_err(|e| Error::Os(format!("screencapture: {e}")))?;
            if !st.success() {
                let _ = std::fs::remove_file(&tmp);
                return Err(Error::Os("screencapture basarisiz (Ekran Kaydi iznini kontrol edin)".into()));
            }
            let jpeg = std::fs::read(&tmp).map_err(|e| Error::Os(e.to_string()))?;
            let _ = std::fs::remove_file(&tmp);
            let (w, h) = jpeg_boyut(&jpeg).unwrap_or((region.w.max(1) as u32, region.h.max(1) as u32));
            let hash = fnv1a(&jpeg);
            Ok(Frame { jpeg, width: w, height: h, region, hash })
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (target, jpeg_boyut(&[]));
            let _ = fnv1a(&[]);
            Err(Error::Unsupported("bu platformda ekran yakalama henuz etkin degil".into()))
        }
    }

    fn monitors(&self) -> Result<Vec<Rect>> {
        #[cfg(target_os = "macos")]
        {
            Ok(cg::monitors())
        }
        #[cfg(not(target_os = "macos"))]
        {
            Ok(vec![Rect { x: 0, y: 0, w: 1920, h: 1080 }])
        }
    }
}

// ---------------------------------------------------------------------------
// Girdi (macOS CoreGraphics CGEvent / osascript)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct InputConfig {
    pub char_gap: Duration,
    pub packet_gap: Duration,
    pub real_keys: bool,
    pub hold: Duration,
    pub step_gap: Duration,
    pub modifier_wait: Duration,
    pub drag_time: Duration,
    pub paste: bool,
}

impl Default for InputConfig {
    fn default() -> Self {
        Self {
            char_gap: Duration::from_millis(8),
            packet_gap: Duration::from_millis(12),
            real_keys: true,
            hold: Duration::from_millis(20),
            step_gap: Duration::from_millis(40),
            modifier_wait: Duration::from_millis(25),
            drag_time: Duration::from_millis(250),
            paste: true,
        }
    }
}

pub struct SendInputDevice {
    _cfg: InputConfig,
}

impl SendInputDevice {
    pub fn new(cfg: InputConfig) -> Self {
        Self { _cfg: cfg }
    }
}

#[cfg(target_os = "macos")]
mod cg_input {
    use ortak::{Button, Error, Result};
    use std::ffi::c_void;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CGPoint {
        x: f64,
        y: f64,
    }

    const K_CG_EVENT_LEFT_MOUSE_DOWN: u32 = 1;
    const K_CG_EVENT_LEFT_MOUSE_UP: u32 = 2;
    const K_CG_EVENT_RIGHT_MOUSE_DOWN: u32 = 3;
    const K_CG_EVENT_RIGHT_MOUSE_UP: u32 = 4;
    const K_CG_EVENT_LEFT_MOUSE_DRAGGED: u32 = 6;
    const K_CG_EVENT_OTHER_MOUSE_DOWN: u32 = 25;
    const K_CG_EVENT_OTHER_MOUSE_UP: u32 = 26;
    const K_CG_MOUSE_BUTTON_LEFT: u32 = 0;
    const K_CG_MOUSE_BUTTON_RIGHT: u32 = 1;
    const K_CG_MOUSE_BUTTON_CENTER: u32 = 2;
    const K_CG_EVENT_FLAG_SHIFT: u64 = 0x0002_0000;
    const K_CG_EVENT_FLAG_CONTROL: u64 = 0x0004_0000;
    const K_CG_EVENT_FLAG_ALTERNATE: u64 = 0x0008_0000;
    const K_CG_EVENT_FLAG_COMMAND: u64 = 0x0010_0000;
    const K_CG_HID_EVENT_TAP: u32 = 0;
    const K_CG_SCROLL_EVENT_UNIT_LINE: u32 = 1;

    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGEventCreateMouseEvent(
            source: *const c_void,
            mouse_type: u32,
            position: CGPoint,
            mouse_button: u32,
        ) -> *mut c_void;
        fn CGEventCreateKeyboardEvent(
            source: *const c_void,
            virtual_key: u16,
            key_down: bool,
        ) -> *mut c_void;
        fn CGEventKeyboardSetUnicodeString(
            event: *mut c_void,
            string_length: usize,
            unicode_string: *const u16,
        );
        fn CGEventCreateScrollWheelEvent(
            source: *const c_void,
            units: u32,
            wheel_count: u32,
            wheel1: i32,
            // C'de degisken sayida; ARM'da yiginda beklenir.
            ...
        ) -> *mut c_void;
        fn CGEventSetFlags(event: *mut c_void, flags: u64);
        fn CGEventSetIntegerValueField(event: *mut c_void, field: u32, value: i64);
        fn CGEventPost(tap: u32, event: *mut c_void);
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFRelease(cf: *const c_void);
    }

    const K_CG_MOUSE_EVENT_CLICK_STATE: u32 = 1;

    fn post_and_release(ev: *mut c_void) -> Result<()> {
        if ev.is_null() {
            return Err(Error::Os("CGEvent olusturulamadi (Erisilebilirlik iznini kontrol edin)".into()));
        }
        unsafe {
            CGEventPost(K_CG_HID_EVENT_TAP, ev);
            CFRelease(ev);
        }
        Ok(())
    }

    pub(super) fn click(x: i32, y: i32, button: Button, count: u8) -> Result<()> {
        let pt = CGPoint { x: x as f64, y: y as f64 };
        let (down_t, up_t, btn) = match button {
            Button::Left => (K_CG_EVENT_LEFT_MOUSE_DOWN, K_CG_EVENT_LEFT_MOUSE_UP, K_CG_MOUSE_BUTTON_LEFT),
            Button::Right => (K_CG_EVENT_RIGHT_MOUSE_DOWN, K_CG_EVENT_RIGHT_MOUSE_UP, K_CG_MOUSE_BUTTON_RIGHT),
            Button::Middle => (K_CG_EVENT_OTHER_MOUSE_DOWN, K_CG_EVENT_OTHER_MOUSE_UP, K_CG_MOUSE_BUTTON_CENTER),
        };
        for c in 1..=count.max(1) {
            unsafe {
                let d = CGEventCreateMouseEvent(std::ptr::null(), down_t, pt, btn);
                if !d.is_null() {
                    CGEventSetIntegerValueField(d, K_CG_MOUSE_EVENT_CLICK_STATE, c as i64);
                }
                post_and_release(d)?;
                let u = CGEventCreateMouseEvent(std::ptr::null(), up_t, pt, btn);
                if !u.is_null() {
                    CGEventSetIntegerValueField(u, K_CG_MOUSE_EVENT_CLICK_STATE, c as i64);
                }
                post_and_release(u)?;
            }
        }
        Ok(())
    }

    pub(super) fn drag(from: (i32, i32), to: (i32, i32)) -> Result<()> {
        let p0 = CGPoint { x: from.0 as f64, y: from.1 as f64 };
        let p1 = CGPoint { x: to.0 as f64, y: to.1 as f64 };
        unsafe {
            post_and_release(CGEventCreateMouseEvent(std::ptr::null(), K_CG_EVENT_LEFT_MOUSE_DOWN, p0, K_CG_MOUSE_BUTTON_LEFT))?;
            for i in 1..=10 {
                let t = i as f64 / 10.0;
                let pm = CGPoint { x: p0.x + (p1.x - p0.x) * t, y: p0.y + (p1.y - p0.y) * t };
                // Ara adim olmazsa da asagidaki birakma gonderilir.
                let _ = post_and_release(CGEventCreateMouseEvent(std::ptr::null(), K_CG_EVENT_LEFT_MOUSE_DRAGGED, pm, K_CG_MOUSE_BUTTON_LEFT));
                std::thread::sleep(std::time::Duration::from_millis(12));
            }
            post_and_release(CGEventCreateMouseEvent(std::ptr::null(), K_CG_EVENT_LEFT_MOUSE_UP, p1, K_CG_MOUSE_BUTTON_LEFT))?;
        }
        Ok(())
    }

    pub(super) fn scroll(dx: i32, dy: i32) -> Result<()> {
        // macOS'ta pozitif wheel1 yukari kaydirir; ortak sozlesmede dy>0 asagi.
        let ev = unsafe {
            CGEventCreateScrollWheelEvent(std::ptr::null(), K_CG_SCROLL_EVENT_UNIT_LINE, 2, -dy, -dx)
        };
        post_and_release(ev)
    }

    pub(super) fn type_text(text: &str) -> Result<()> {
        let utf16: Vec<u16> = text.encode_utf16().collect();
        for chunk in utf16.chunks(20) {
            unsafe {
                let down = CGEventCreateKeyboardEvent(std::ptr::null(), 0, true);
                if !down.is_null() {
                    CGEventKeyboardSetUnicodeString(down, chunk.len(), chunk.as_ptr());
                }
                post_and_release(down)?;
                let up = CGEventCreateKeyboardEvent(std::ptr::null(), 0, false);
                if !up.is_null() {
                    CGEventKeyboardSetUnicodeString(up, chunk.len(), chunk.as_ptr());
                }
                post_and_release(up)?;
            }
        }
        Ok(())
    }

    fn keycode(name: &str) -> Option<u16> {
        Some(match name {
            "a" => 0, "s" => 1, "d" => 2, "f" => 3, "h" => 4, "g" => 5, "z" => 6, "x" => 7,
            "c" => 8, "v" => 9, "b" => 11, "q" => 12, "w" => 13, "e" => 14, "r" => 15,
            "y" => 16, "t" => 17, "1" => 18, "2" => 19, "3" => 20, "4" => 21, "6" => 22,
            "5" => 23, "=" => 24, "9" => 25, "7" => 26, "-" => 27, "8" => 28, "0" => 29,
            "]" => 30, "o" => 31, "u" => 32, "[" => 33, "i" => 34, "p" => 35,
            "return" | "enter" => 36, "l" => 37, "j" => 38, "k" => 40, "n" => 45, "m" => 46,
            "tab" => 48, "space" => 49, "backspace" => 51, "delete" | "del" => 117, "esc" | "escape" => 53,
            "left" => 123, "right" => 124, "down" => 125, "up" => 126,
            "home" => 115, "end" => 119, "pageup" => 116, "pagedown" => 121,
            "f1" => 122, "f2" => 120, "f3" => 99, "f4" => 118, "f5" => 96, "f6" => 97,
            "f7" => 98, "f8" => 100, "f9" => 101, "f10" => 109, "f11" => 103, "f12" => 111,
            _ => return None,
        })
    }

    pub(super) fn key(combo: &str) -> Result<()> {
        let mut flags = 0u64;
        let mut main_key = None;
        for part in combo.split('+').map(|p| p.trim().to_ascii_lowercase()) {
            match part.as_str() {
                "cmd" | "command" | "super" | "meta" | "win" => flags |= K_CG_EVENT_FLAG_COMMAND,
                "ctrl" | "control" => flags |= K_CG_EVENT_FLAG_CONTROL,
                "alt" | "option" | "opt" => flags |= K_CG_EVENT_FLAG_ALTERNATE,
                "shift" => flags |= K_CG_EVENT_FLAG_SHIFT,
                other => main_key = Some(other.to_string()),
            }
        }
        let code = main_key
            .as_deref()
            .and_then(keycode)
            .ok_or_else(|| Error::Unsupported(format!("bilinmeyen tus: {combo}")))?;
        unsafe {
            let down = CGEventCreateKeyboardEvent(std::ptr::null(), code, true);
            if !down.is_null() && flags != 0 {
                CGEventSetFlags(down, flags);
            }
            post_and_release(down)?;
            let up = CGEventCreateKeyboardEvent(std::ptr::null(), code, false);
            if !up.is_null() && flags != 0 {
                CGEventSetFlags(up, flags);
            }
            post_and_release(up)?;
        }
        Ok(())
    }
}

impl Input for SendInputDevice {
    fn click(&self, stop: &StopToken, x: i32, y: i32, button: Button, count: u8) -> Result<()> {
        stop.check()?;
        #[cfg(target_os = "macos")]
        {
            cg_input::click(x, y, button, count)
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (x, y, button, count);
            Err(Error::Unsupported("bu platformda fare kontrolu etkin degil".into()))
        }
    }

    fn type_text(&self, stop: &StopToken, text: &str) -> Result<()> {
        stop.check()?;
        #[cfg(target_os = "macos")]
        {
            cg_input::type_text(text)
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = text;
            Err(Error::Unsupported("bu platformda yazi gonderimi etkin degil".into()))
        }
    }

    fn key(&self, stop: &StopToken, combo: &str) -> Result<()> {
        stop.check()?;
        #[cfg(target_os = "macos")]
        {
            cg_input::key(combo)
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = combo;
            Err(Error::Unsupported("bu platformda tus gonderimi etkin degil".into()))
        }
    }

    fn scroll(&self, stop: &StopToken, dx: i32, dy: i32, _at: Option<(i32, i32)>) -> Result<()> {
        stop.check()?;
        #[cfg(target_os = "macos")]
        {
            cg_input::scroll(dx, dy)
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (dx, dy);
            Err(Error::Unsupported("bu platformda kaydirma etkin degil".into()))
        }
    }

    fn drag(&self, stop: &StopToken, from: (i32, i32), to: (i32, i32)) -> Result<()> {
        stop.check()?;
        #[cfg(target_os = "macos")]
        {
            cg_input::drag(from, to)
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (from, to);
            Err(Error::Unsupported("bu platformda surukleme etkin degil".into()))
        }
    }

    fn release_all(&self) {}
}

// ---------------------------------------------------------------------------
// Nobetci / PhysicalLog / Guard (Unix uyumlu)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhysicalKind {
    Key,
    MouseButton,
    Wheel,
    MouseMove,
}

#[derive(Debug, Clone, Copy)]
pub struct PhysicalInput {
    pub kind: PhysicalKind,
    pub at: Instant,
    pub tick: u32,
    pub seq: u64,
}

#[derive(Clone, Default)]
pub struct PhysicalLog(Arc<Mutex<Option<PhysicalInput>>>);

impl PhysicalLog {
    pub fn last(&self) -> Option<PhysicalInput> {
        *self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub fn since(&self, since: Instant) -> Option<PhysicalInput> {
        self.last().filter(|p| p.at >= since)
    }
}

pub struct Guard {
    _token: StopToken,
    active: std::sync::atomic::AtomicBool,
    log: PhysicalLog,
}

impl Guard {
    pub fn start(token: StopToken) -> Result<Guard> {
        Self::start_with(token, GuardConfig::default())
    }

    pub fn start_with(token: StopToken, _cfg: GuardConfig) -> Result<Guard> {
        Ok(Guard {
            _token: token,
            active: std::sync::atomic::AtomicBool::new(false),
            log: PhysicalLog::default(),
        })
    }

    pub fn set_active(&self, on: bool) {
        self.active.store(on, std::sync::atomic::Ordering::SeqCst);
    }

    pub fn is_active(&self) -> bool {
        self.active.load(std::sync::atomic::Ordering::SeqCst)
    }

    pub fn physical(&self) -> PhysicalLog {
        self.log.clone()
    }

    pub fn ping(&self, _timeout: Duration) -> Option<Duration> {
        Some(Duration::ZERO)
    }
}

pub fn pause_cause() -> String {
    "yok".into()
}

#[derive(Debug, Clone, Copy)]
pub struct GuardConfig {
    pub double_esc_ms: u64,
    pub idle_ms: u64,
    pub deadband_px: i32,
}

impl Default for GuardConfig {
    fn default() -> Self {
        Self { double_esc_ms: 400, idle_ms: 1500, deadband_px: 8 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Key { vk: u8, down: bool },
    Button { down: bool },
    Wheel,
    Move(i32, i32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Ignore,
    Pause,
    Stop,
}

pub struct GuardLogic {
    _cfg: GuardConfig,
}

impl GuardLogic {
    pub fn new(cfg: GuardConfig) -> Self {
        Self { _cfg: cfg }
    }
    pub fn observe(&mut self, _e: Event, ours: bool, active: bool, _now: u64) -> Decision {
        if !ours && active {
            Decision::Pause
        } else {
            Decision::Ignore
        }
    }
    pub fn tick(&mut self, _now: u64, _is_down: impl Fn(u8) -> bool) -> bool {
        false
    }
}

// Keep unused imports silent on non-macOS targets.
#[allow(dead_code)]
fn _check_guard_state(_s: GuardState, _w: WindowInfo) {}
