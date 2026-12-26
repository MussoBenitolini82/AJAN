//! SendInput ile fare ve klavye. Her kayit EVENT_TAG tasir; basili tutulan her sey izlenir.
//! Freefall `win/input.rs` + `keys.rs` ve DeskDive `win32/input.rs` dosyalarindan uyarlandi
//! (MIT, Freefall contributors / DeskDive contributors).
use crate::dpi::PhysicalPixels;
use crate::pano::{class_of, Board, WinBoard, RENDER_WAIT};
use crate::tus::{self, Combo};
use ortak::{Button, Error, Input, Rect, Result, StopToken, EVENT_TAG};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};
use unicode_normalization::UnicodeNormalization;
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, POINT, TRUE, WPARAM};
use windows::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTONULL};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InputConfig {
    /// Yazilan karakterler arasi bekleme. Freefall olcumu (Win11 Not Defteri): 15 ms 30/30 dogru,
    /// 6 ms 3 denemede 1 bozuk. Bu makinede olcmek icin `tests/canli.rs` (ignore).
    pub char_gap: Duration,
    /// Klavyede olmayan karakterin (emoji, @, €) oncesinde ve sonrasinda beklenen sure: Windows 11
    /// Not Defteri VK_PACKET karakterini gec okur, hizli gelirse sonrakiyle karistirir.
    pub packet_gap: Duration,
    /// Duzende olan harfleri karakter yerine gercek tus basisiyla gonder.
    pub real_keys: bool,
    /// Tus ve fare dugmesinin basili kalma suresi.
    pub hold: Duration,
    /// Tek tus ve kisayolun basili kalma suresi: oyunlar klavyeye kare basina bir kez (30-60/sn) bakar.
    pub key_hold: Duration,
    /// Coklu tiklamada ve cark adimlarinda ara.
    pub step_gap: Duration,
    /// Kullanici degistirici tusu birakmazsa Paused donmeden once beklenen sure.
    pub modifier_wait: Duration,
    /// Surukleme hareketinin toplam suresi.
    pub drag_time: Duration,
    /// Uzunca metin tek tek yazilmak yerine Ctrl+V ile yapistirilir; kullanicinin panosu geri konur.
    pub paste: bool,
}
impl Default for InputConfig {
    fn default() -> Self {
        let ms = Duration::from_millis;
        Self { char_gap: ms(25), packet_gap: ms(30), real_keys: true, hold: ms(10), key_hold: ms(35), step_gap: ms(15), modifier_wait: ms(400), drag_time: ms(300), paste: true }
    }
}

const MAX_SCROLL: i32 = 100;
const DRAG_STEPS: i32 = 24;
/// Uzun beklemeler bu dilimlerle bolunur; durdurma gecikmesinin ust siniri.
const SLICE: Duration = Duration::from_millis(5);
const MODIFIERS: [VIRTUAL_KEY; 5] = [VK_SHIFT, VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN];
const BUTTONS: [VIRTUAL_KEY; 3] = [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON];
/// Hicbir seye atanmamis tus: Win/Alt tek basina birakilinca menu acilmasin diye basilir.
const MASK_KEY: u16 = 0xE8;
/// Bundan kisa metin panoya degmez, tusla yazilir.
const PASTE_MIN: usize = 5;
/// Ctrl, hedef panoyu okuyana kadar (en cok bu kadar) basili kalir: Windows 11 Not Defteri
/// degistiriciyi gec okur, erken birakilirsa duz "v" yazar.
const CTRL_HOLD: Duration = Duration::from_millis(150);
/// Donmus hedef Ctrl+V'yi sonradan isleyebilir; eski pano o arada gorunmesin diye en uzun bekleme.
const HUNG_WAIT: Duration = Duration::from_secs(8);
/// Ctrl+V'nin yapistirma olmadigi ya da panonun gec aktarildigi pencereler: konsollar ve uzak masaustu.
const NO_PASTE: [&str; 6] =
    ["ConsoleWindowClass", "CASCADIA_HOSTING_WINDOW_CLASS", "VirtualConsoleClass", "mintty", "PuTTY", "TscShellContainerClass"];

/// Isletim sistemi cagrilari; testte sahte surum kullanilir.
trait Os: Send + Sync {
    fn send(&self, inputs: &[INPUT]) -> usize;
    fn is_down(&self, vk: VIRTUAL_KEY) -> bool;
    fn desktop(&self) -> Result<Rect>;
    fn on_monitor(&self, x: i32, y: i32) -> bool;
    fn cursor(&self) -> Result<(i32, i32)>;
    fn foreground(&self) -> isize;
    fn scan_char(&self, c: char) -> i16;
    /// Karakter tek tusla (en cok Shift ile) aynen yaziliyorsa tusu ve Shift gerekip gerekmedigi.
    fn plain_key(&self, c: char) -> Option<(u16, bool)>;
    fn scan_code(&self, vk: u16) -> u32;
    fn swapped(&self) -> bool;
    fn class(&self, window: isize) -> String;
    /// Pencerenin, icindeki ve odaktaki denetimlerin surecleri (WebView ve Store ayri surectedir).
    fn pids(&self, window: isize) -> Vec<u32>;
    fn responds(&self, window: isize) -> bool;
}

struct Win;
/// GetKeyState, is parcacigi tus iletisi okudukca guncellenir; ileti okumayan parcacikta bayat kalir.
/// Yeni parcacik sistemdeki durumla baslar.
fn buyuk_kilit() -> bool {
    std::thread::spawn(|| unsafe { GetKeyState(i32::from(VK_CAPITAL.0)) } & 1 != 0).join().unwrap_or(false)
}

impl Win {
    /// Odaktaki denetimin klavye duzeni; Store uygulamasinda odak, cerceveden baska parcaciktadir.
    fn layout(&self) -> HKL {
        unsafe {
            let mut g = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
            let focus = GetGUIThreadInfo(0, &mut g).is_ok() && !g.hwndFocus.is_invalid();
            let h = if focus { g.hwndFocus } else { GetForegroundWindow() };
            GetKeyboardLayout(GetWindowThreadProcessId(h, None))
        }
    }
}
impl Os for Win {
    fn send(&self, inputs: &[INPUT]) -> usize {
        let esc = |i: &INPUT| i.r#type == INPUT_KEYBOARD && unsafe { i.Anonymous.ki.wVk } == VK_ESCAPE;
        if inputs.iter().any(esc) {
            crate::kanca::mark_own_esc();
        }
        let _px = PhysicalPixels::enter();
        unsafe { SendInput(inputs, size_of::<INPUT>() as i32) as usize }
    }
    fn is_down(&self, vk: VIRTUAL_KEY) -> bool {
        unsafe { GetAsyncKeyState(i32::from(vk.0)) < 0 }
    }
    fn desktop(&self) -> Result<Rect> {
        Ok(PhysicalPixels::enter()?.desktop())
    }
    fn on_monitor(&self, x: i32, y: i32) -> bool {
        PhysicalPixels::enter()
            .is_ok_and(|_px| !unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONULL) }.is_invalid())
    }
    fn cursor(&self) -> Result<(i32, i32)> {
        let _px = PhysicalPixels::enter()?;
        let mut p = POINT::default();
        unsafe { GetCursorPos(&mut p) }.map_err(|e| crate::os_err("GetCursorPos", e))?;
        Ok((p.x, p.y))
    }
    fn foreground(&self) -> isize {
        unsafe { GetForegroundWindow() }.0 as isize
    }
    fn scan_char(&self, c: char) -> i16 {
        let mut buf = [0; 2];
        match c.encode_utf16(&mut buf) {
            [unit] => unsafe { VkKeyScanExW(*unit, self.layout()) },
            _ => -1,
        }
    }
    fn plain_key(&self, c: char) -> Option<(u16, bool)> {
        // Cince, Japonca ve Korece duzenlerde tuslar IME'ye gider.
        let ime = matches!(self.layout().0 as usize & 0x3FF, 0x04 | 0x11 | 0x12);
        // Olu tuslar sonraki harfle birlesir; Caps Lock harfin buyuklugunu degistirir.
        let caps = c.is_alphabetic() && buyuk_kilit();
        if ime || caps || "^~`´¨¸˙˚°".contains(c) {
            return None;
        }
        let k = self.scan_char(c);
        match (k as u16) >> 8 {
            shift @ (0 | 1) => Some((k as u16 & 0xFF, shift == 1)),
            _ => None,
        }
    }
    fn scan_code(&self, vk: u16) -> u32 {
        unsafe { MapVirtualKeyExW(u32::from(vk), MAPVK_VK_TO_VSC_EX, self.layout()) }
    }
    fn swapped(&self) -> bool {
        unsafe { GetSystemMetrics(SM_SWAPBUTTON) != 0 }
    }
    fn class(&self, window: isize) -> String {
        class_of(HWND(window as *mut _))
    }
    fn pids(&self, window: isize) -> Vec<u32> {
        unsafe extern "system" fn each(h: HWND, out: LPARAM) -> BOOL {
            let out = &mut *(out.0 as *mut Vec<u32>);
            let mut pid = 0;
            GetWindowThreadProcessId(h, Some(&mut pid));
            if pid != 0 && !out.contains(&pid) {
                out.push(pid);
            }
            TRUE
        }
        // Sifirda EnumChildWindows butun programlari sayar; pano hepsine acilirdi.
        if window == 0 {
            return vec![];
        }
        let window = HWND(window as *mut _);
        let mut pids: Vec<u32> = Vec::new();
        let out = LPARAM(&mut pids as *mut _ as isize);
        unsafe {
            let _ = each(window, out);
            let _ = EnumChildWindows(window, Some(each), out);
            let mut g = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
            if GetGUIThreadInfo(0, &mut g).is_ok() && !g.hwndFocus.is_invalid() {
                let _ = each(g.hwndFocus, out);
            }
        }
        pids
    }
    fn responds(&self, window: isize) -> bool {
        let h = HWND(window as *mut _);
        // Kapanmis pencere artik yapistiramaz; beklemeye gerek yok.
        unsafe {
            !IsWindow(h).as_bool()
                || SendMessageTimeoutW(h, WM_NULL, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, 200, None).0 != 0
        }
    }
}

/// Birakilmasi gereken sey.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Held {
    Key { vk: u16, scan: u16, flags: KEYBD_EVENT_FLAGS },
    Mouse(MOUSE_EVENT_FLAGS),
}
impl Held {
    fn input(self, up: bool) -> INPUT {
        match self {
            Held::Key { vk, scan, flags } => {
                key_input(vk, scan, if up { flags | KEYEVENTF_KEYUP } else { flags })
            }
            // Windows'ta her *UP bayragi, *DOWN bayraginin iki katidir.
            Held::Mouse(down) => mouse_input(0, 0, 0, if up { MOUSE_EVENT_FLAGS(down.0 << 1) } else { down }),
        }
    }
}

fn key_input(vk: u16, scan: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT { wVk: VIRTUAL_KEY(vk), wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: EVENT_TAG },
        },
    }
}
fn mouse_input(dx: i32, dy: i32, data: i32, flags: MOUSE_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT { dx, dy, mouseData: data as u32, dwFlags: flags, time: 0, dwExtraInfo: EVENT_TAG },
        },
    }
}

/// `ortak::Input`'un SendInput uygulamasi. Islemler sirayla yurur; `release_all` kanca parcacigi disinda her an cagrilabilir.
pub struct SendInputDevice {
    cfg: InputConfig,
    os: Box<dyn Os>,
    board: Box<dyn Board>,
    render_wait: Duration,
    turn: Mutex<()>,
    held: Mutex<Vec<Held>>,
}

impl Default for SendInputDevice {
    fn default() -> Self {
        Self::new(InputConfig::default())
    }
}
impl Drop for SendInputDevice {
    fn drop(&mut self) {
        self.release_all();
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Islemin basindaki donem: duraklama arada kalkmis olsa bile yarim is surmez.
struct Watch<'a> {
    stop: &'a StopToken,
    epoch: u64,
}
impl<'a> Watch<'a> {
    fn new(stop: &'a StopToken) -> Result<Self> {
        let epoch = stop.epoch();
        stop.check()?;
        Ok(Self { stop, epoch })
    }
    fn check(&self) -> Result<()> {
        self.stop.check()?;
        if self.stop.epoch() != self.epoch { Err(Error::Paused) } else { Ok(()) }
    }
    fn sleep(&self, d: Duration) -> Result<()> {
        let end = Instant::now() + d;
        loop {
            self.check()?;
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(());
            }
            std::thread::sleep(left.min(SLICE));
        }
    }
}

impl SendInputDevice {
    pub fn new(cfg: InputConfig) -> Self {
        Self::with_os(cfg, Box::new(Win), Box::new(WinBoard))
    }
    fn with_os(cfg: InputConfig, os: Box<dyn Os>, board: Box<dyn Board>) -> Self {
        Self { cfg, os, board, render_wait: RENDER_WAIT, turn: Mutex::new(()), held: Mutex::new(Vec::new()) }
    }

    /// Ortak cerceve: sira, donem, kullanicinin basili tuslari, hata halinde birakma.
    fn run(&self, stop: &StopToken, blockers: &[VIRTUAL_KEY], f: impl FnOnce(&Watch) -> Result<()>) -> Result<()> {
        let _turn = lock(&self.turn);
        let w = Watch::new(stop)?;
        // Onceki islemden birakilamayan tus, kullanicinin tusu sanilmasin.
        self.release_all();
        if !lock(&self.held).is_empty() {
            return Err(Error::Os("onceki tuslar birakilamadi".into()));
        }
        let r = self.hands_off(&w, blockers).and_then(|()| f(&w));
        if r.is_err() {
            self.release_all();
        }
        r
    }

    /// Biz bir sey basili tutmuyorken basili olan tus kullanicinindir.
    fn hands_off(&self, w: &Watch, keys: &[VIRTUAL_KEY]) -> Result<()> {
        let end = Instant::now() + self.cfg.modifier_wait;
        while keys.iter().any(|&k| self.os.is_down(k)) {
            if Instant::now() >= end {
                return Err(Error::Paused);
            }
            w.sleep(SLICE)?;
        }
        w.check()
    }

    fn send(&self, inputs: &[INPUT]) -> Result<()> {
        let sent = self.os.send(inputs);
        if sent == inputs.len() {
            return Ok(());
        }
        Err(Error::Os(format!("SendInput {sent}/{} kayit kabul etti", inputs.len())))
    }

    /// Kilit denetim, gonderim ve kayit boyunca tutulur: araya giren release_all ya bu basisi
    /// gorur ya da basis hic olmaz. Kabul edilmeyen basis kaydedilmez.
    fn down(&self, w: &Watch, h: Held) -> Result<()> {
        let mut held = lock(&self.held);
        w.check()?;
        self.send(&[h.input(false)])?;
        held.push(h);
        Ok(())
    }
    fn up(&self, h: Held) -> Result<()> {
        let mut held = lock(&self.held);
        // Baska parcacik birakmis olabilir; ikinci kez birakmak kullanicinin tusunu birakabilir.
        if held.contains(&h) {
            self.send(&[h.input(true)])?;
            held.retain(|x| *x != h);
        }
        Ok(())
    }

    fn key_of(&self, vk: u16) -> Held {
        let scan = self.os.scan_code(vk);
        let flags = if tus::extended(vk, scan) { KEYEVENTF_EXTENDEDKEY } else { KEYBD_EVENT_FLAGS(0) };
        Held::Key { vk, scan: scan as u16 & 0xFF, flags }
    }

    fn press(&self, w: &Watch, keys: &[u16]) -> Result<()> {
        let keys: Vec<Held> = keys.iter().map(|&vk| self.key_of(vk)).collect();
        for &k in &keys {
            self.down(w, k)?;
        }
        // Basis uygulamaya ulasti: simdi dokunulsa da is yapilmistir, "duraklatildi" denirse ikinci kez basilir.
        let _ = w.sleep(self.cfg.key_hold);
        keys.iter().rev().try_for_each(|&k| self.up(k))
    }

    /// true: gercek tusla yazildi. Butun kayitlar tek cagrida gider, araya girdi giremez.
    fn type_key(&self, w: &Watch, c: char) -> Result<bool> {
        let Some((vk, shift)) = self.os.plain_key(c) else { return Ok(false) };
        w.check()?;
        let mut keys = vec![self.key_of(vk)];
        if shift {
            keys.insert(0, self.key_of(VK_SHIFT.0));
        }
        let mut records: Vec<INPUT> = keys.iter().map(|k| k.input(false)).collect();
        records.extend(keys.iter().rev().map(|k| k.input(true)));
        let sent = self.os.send(&records);
        if sent < records.len() {
            let pressed = sent.min(keys.len());
            let released = sent.saturating_sub(keys.len());
            for k in keys[..pressed].iter().rev().skip(released) {
                self.os.send(&[k.input(true)]);
            }
            return Err(Error::Os(format!("SendInput {sent}/{} kayit kabul etti", records.len())));
        }
        Ok(true)
    }

    fn type_char(&self, w: &Watch, c: char) -> Result<()> {
        w.check()?;
        // Vekil cift tek cagrida gider; ikisi ayrilirsa bozuk karakter olusur.
        let mut units = [0; 2];
        let mut records = Vec::with_capacity(4);
        for &u in c.encode_utf16(&mut units).iter() {
            records.push(key_input(0, u, KEYEVENTF_UNICODE));
            records.push(key_input(0, u, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP));
        }
        let sent = self.os.send(&records);
        if sent < records.len() {
            if sent % 2 == 1 {
                self.os.send(&records[sent..=sent]); // yarim kalan basisin birakmasi
            }
            return Err(Error::Os(format!("SendInput {sent}/{} kayit kabul etti", records.len())));
        }
        Ok(())
    }

    fn same_front(&self, front: isize, done: usize) -> Result<()> {
        if self.os.foreground() == front {
            return Ok(());
        }
        Err(Error::Stale(format!("yazarken pencere degisti ({done} karakter yazildi)")))
    }

    /// Ok(false): pano guvenli degil, hicbir sey yapilmadi. Her cikista `offer` birakilir ve
    /// kullanicinin panosu geri konur; panikte de.
    fn paste(&self, w: &Watch, front: isize, text: &str, done: usize) -> Result<bool> {
        if NO_PASTE.contains(&self.os.class(front).as_str()) {
            return Ok(false);
        }
        let Some(offer) = self.board.offer(text) else { return Ok(false) };
        self.hands_off(w, &MODIFIERS)?;
        let (ctrl, v) = (self.key_of(VK_LCONTROL.0), self.key_of(VK_V.0));
        let pids = self.os.pids(front);
        self.same_front(front, done)?;
        self.down(w, ctrl)?;
        let pressed = w.sleep(self.cfg.hold).and_then(|()| self.same_front(front, done)).and_then(|()| {
            offer.arm(pids);
            self.down(w, v)
        });
        if let Err(e) = pressed {
            // V gitmedi: hedef bir sey istemeyecek.
            offer.disarm();
            self.release_all();
            return Err(e);
        }
        let start = Instant::now();
        let mut failed = w.sleep(self.cfg.hold).and_then(|()| self.up(v)).err();
        let mut ctrl_held = true;
        let read = loop {
            if failed.is_none() {
                failed = w.check().err();
            }
            let (read, waited) = (offer.requested(), start.elapsed());
            if ctrl_held && (read || failed.is_some() || waited >= CTRL_HOLD) {
                ctrl_held = false;
                // Hatada V de basili kalmis olabilir.
                let up = if failed.is_some() { self.release_all(); Ok(()) } else { self.up(ctrl) };
                failed = failed.or(up.err());
            }
            if failed.is_some() {
                offer.cancel();
            }
            if read {
                break true;
            }
            if waited >= self.render_wait && (waited >= HUNG_WAIT || self.os.responds(front)) {
                break false;
            }
            std::thread::sleep(Duration::from_millis(2));
        };
        drop(offer); // hedefin istegini ve payini bekler, sonra panoyu geri koyar
        match failed {
            Some(e) => Err(e),
            None if read => Ok(true),
            None => Err(Error::Stale("metin yapistirilmadi: hedef panoyu okumadi".into())),
        }
    }

    fn type_text_mode(&self, stop: &StopToken, text: &str, allow_paste: bool) -> Result<()> {
        // NFC: "I" + birlesen nokta tek "İ" olarak gitsin.
        let text: String = text.replace("\r\n", "\n").replace('\r', "\n").nfc().collect();
        if let Some(c) = text.chars().find(|c| c.is_control() && !matches!(c, '\n' | '\t')) {
            return Err(Error::Unsupported(format!("denetim karakteri U+{:04X}", c as u32)));
        }
        self.run(stop, &MODIFIERS, |w| {
            let front = self.os.foreground();
            let chars: Vec<char> = text.chars().collect();
            let key = |c: &char| matches!(c, '\n' | '\t');
            let mut paste = allow_paste;
            let mut i = 0;
            while i < chars.len() {
                if i > 0 {
                    w.sleep(self.cfg.char_gap)?;
                    self.hands_off(w, &MODIFIERS)?;
                    self.same_front(front, i)?;
                }
                let run = chars[i..].iter().position(key).unwrap_or(chars.len() - i);
                if paste && run >= PASTE_MIN && (i == 0 || key(&chars[i - 1])) {
                    paste = self.paste(w, front, &chars[i..i + run].iter().collect::<String>(), i)?;
                    if paste {
                        i += run;
                        continue;
                    }
                }
                let c = chars[i];
                i += 1;
                match c {
                    '\n' => self.press(w, &[VK_RETURN.0])?,
                    '\t' => self.press(w, &[VK_TAB.0])?,
                    c if self.cfg.real_keys && self.type_key(w, c)? => {}
                    c => {
                        w.sleep(self.cfg.packet_gap)?;
                        self.type_char(w, c)?;
                        w.sleep(self.cfg.packet_gap)?;
                    }
                }
            }
            Ok(())
        })
    }

    /// Yalniz hareketi gonderir.
    fn move_raw(&self, desk: Rect, x: i32, y: i32) -> Result<()> {
        self.send(&[mouse_input(
            absolute(x, desk.x, desk.w),
            absolute(y, desk.y, desk.h),
            0,
            MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
        )])
    }

    fn on_screen(&self, (x, y): (i32, i32)) -> Result<()> {
        if self.os.on_monitor(x, y) { Ok(()) } else { Err(Error::Stale(format!("({x}, {y}) ekranin disinda"))) }
    }

    /// Gider ve vardigini dogrular: kullanici ayni anda oynattiysa yanlis yere basilmaz.
    fn move_to(&self, w: &Watch, x: i32, y: i32) -> Result<()> {
        self.on_screen((x, y))?;
        let desk = self.os.desktop()?;
        w.check()?;
        self.move_raw(desk, x, y)?;
        let start = Instant::now();
        let mut again = true;
        loop {
            let (cx, cy) = self.os.cursor()?;
            if cx.abs_diff(x) <= 1 && cy.abs_diff(y) <= 1 {
                return Ok(());
            }
            // Farkli DPI'li monitore geciste ilk hareket sapabilir; yalniz bir kez yinelenir.
            if again && start.elapsed() >= Duration::from_millis(15) {
                again = false;
                w.check()?;
                self.move_raw(desk, x, y)?;
                continue;
            }
            if start.elapsed() >= Duration::from_millis(50) {
                return Err(Error::Stale("fare hedefe gitmedi".into()));
            }
            w.sleep(Duration::from_millis(1))?;
        }
    }

    fn button_of(&self, b: Button) -> Held {
        // SendInput fiziksel dugmeyi basar; tuslar degistirilmisse Windows geri cevirir.
        Held::Mouse(match (b, self.os.swapped()) {
            (Button::Left, false) | (Button::Right, true) => MOUSEEVENTF_LEFTDOWN,
            (Button::Right, false) | (Button::Left, true) => MOUSEEVENTF_RIGHTDOWN,
            (Button::Middle, _) => MOUSEEVENTF_MIDDLEDOWN,
        })
    }
}

/// Piksel ortasi: Windows hangi yone yuvarlarsa yuvarlasin ayni piksele duser.
fn absolute(v: i32, origin: i32, size: i32) -> i32 {
    ((i64::from(v) - i64::from(origin)) * 2 + 1).saturating_mul(32_768).div_euclid(i64::from(size.max(1))) as i32
}

impl Input for SendInputDevice {
    fn click(&self, stop: &StopToken, x: i32, y: i32, button: Button, count: u8) -> Result<()> {
        if !(1..=3).contains(&count) {
            return Err(Error::Unsupported(format!("{count} tiklama")));
        }
        self.run(stop, &[&MODIFIERS[..], &BUTTONS[..]].concat(), |w| {
            self.move_to(w, x, y)?;
            let b = self.button_of(button);
            for i in 0..count {
                if i > 0 {
                    w.sleep(self.cfg.step_gap)?;
                }
                self.down(w, b)?;
                // Tik ulasti: bkz. `press`.
                let _ = w.sleep(self.cfg.hold);
                self.up(b)?;
            }
            Ok(())
        })
    }

    /// Odak baska pencereye gecerse Stale: metnin kalani yanlis yere yazilmaz.
    fn type_text(&self, stop: &StopToken, text: &str) -> Result<()> {
        self.type_text_mode(stop, text, self.cfg.paste)
    }

    fn type_secret(&self, stop: &StopToken, text: &str) -> Result<()> {
        if text.chars().any(char::is_control) {
            return Err(Error::Unsupported("parolada denetim karakteri olamaz".into()));
        }
        self.type_text_mode(stop, text, false)
    }

    fn key(&self, stop: &StopToken, combo: &str) -> Result<()> {
        let combo: String = combo.nfc().collect();
        // Cozumleme sira ve bekleme bittikten sonra: duzen, tuslarin gidecegi pencereninki olsun.
        self.run(stop, &MODIFIERS, |w| match tus::parse(&combo, |c| self.os.scan_char(c))? {
            Combo::Keys(keys) => self.press(w, &keys),
            Combo::Char(c) => self.type_char(w, c),
        })
    }

    fn scroll(&self, stop: &StopToken, dx: i32, dy: i32, at: Option<(i32, i32)>) -> Result<()> {
        if dx.unsigned_abs().max(dy.unsigned_abs()) > MAX_SCROLL as u32 {
            return Err(Error::Unsupported(format!("en cok {MAX_SCROLL} cark adimi")));
        }
        self.run(stop, &MODIFIERS, |w| {
            if let Some((x, y)) = at {
                self.move_to(w, x, y)?;
            }
            // Windows'ta arti carkin yonu yukari ve sagdir.
            let notch = WHEEL_DELTA as i32;
            for (n, delta, flag) in [(dy, -notch, MOUSEEVENTF_WHEEL), (dx, notch, MOUSEEVENTF_HWHEEL)] {
                for _ in 0..n.abs() {
                    w.check()?;
                    self.send(&[mouse_input(0, 0, delta * n.signum(), flag)])?;
                    w.sleep(self.cfg.step_gap)?;
                }
            }
            Ok(())
        })
    }

    fn drag(&self, stop: &StopToken, from: (i32, i32), to: (i32, i32)) -> Result<()> {
        self.run(stop, &[&MODIFIERS[..], &BUTTONS[..]].concat(), |w| {
            self.on_screen(to)?;
            self.move_to(w, from.0, from.1)?;
            let desk = self.os.desktop()?;
            let b = self.button_of(Button::Left);
            self.down(w, b)?;
            let lerp = |a: i32, b: i32, i: i32| {
                (i64::from(a) + (i64::from(b) - i64::from(a)) * i64::from(i) / i64::from(DRAG_STEPS)) as i32
            };
            let r = (|| {
                w.sleep(self.cfg.hold * 4)?;
                for i in 1..DRAG_STEPS {
                    w.check()?;
                    self.move_raw(desk, lerp(from.0, to.0, i), lerp(from.1, to.1, i))?;
                    w.sleep(self.cfg.drag_time / DRAG_STEPS as u32)?;
                }
                self.move_to(w, to.0, to.1)?;
                w.sleep(self.cfg.hold * 4)
            })();
            if r.is_err() {
                // Yarida kesildi: tasinan sey aradaki klasore dusmesin, basladigi yere birakilir.
                let _ = self.move_raw(desk, from.0, from.1);
            }
            r?;
            self.up(b)
        })
    }

    /// Birakilamayanlar listede kalir, sonraki cagri yeniden dener. Her parcaciktan cagrilabilir,
    /// KANCA PARCACIGI HARIC: SendInput kanca yanitini bekler, orada cagrilirsa kanca zaman asimina ugrar.
    /// `giris` kancalari yalniz StopToken'i degistirir ve bu kilidi hic almaz.
    fn release_all(&self) {
        let mut held = lock(&self.held);
        if held.is_empty() {
            return;
        }
        let menu_key = |h: &Held| matches!(h, Held::Key { vk, .. } if [VK_LWIN.0, VK_LMENU.0].contains(vk));
        if held.iter().any(menu_key) {
            for flags in [KEYBD_EVENT_FLAGS(0), KEYEVENTF_KEYUP] {
                self.os.send(&[key_input(MASK_KEY, 0, flags)]);
            }
        }
        let mut left: Vec<Held> = held.drain(..).rev().filter(|h| self.os.send(&[h.input(true)]) != 1).collect();
        left.reverse();
        *held = left;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pano::sahte;
    use std::sync::Arc;

    type OnV = Box<dyn FnMut() -> Option<String> + Send>;

    /// Gonderilenleri toplar; canli masaustune hicbir sey gitmez.
    #[derive(Default)]
    struct Fake {
        log: Mutex<Vec<String>>,
        cursor: Mutex<(i32, i32)>,
        down: Mutex<Vec<u16>>,
        /// Bu kadar cagridan sonra jeton durdurulur.
        stop_after: Option<(usize, StopToken)>,
        /// Bu cagri hic kayit kabul etmez / yarim kabul eder.
        fail_at: Option<(usize, usize)>,
        calls: Mutex<usize>,
        front: Mutex<Vec<isize>>,
        /// Ilk bu kadar fare hareketi hedefe varmaz.
        lost_moves: Mutex<usize>,
        /// Ilk gonderim surerken calisir.
        during: Mutex<Option<Box<dyn FnOnce() + Send>>>,
        /// V basilinca calisir: hedefin pano davranisi.
        on_v: Mutex<Option<OnV>>,
        class: &'static str,
    }
    const DESK: Rect = Rect { x: -1920, y: -100, w: 4480, h: 1440 };

    impl Os for Arc<Fake> {
        fn send(&self, inputs: &[INPUT]) -> usize {
            let n = {
                let mut c = lock(&self.calls);
                *c += 1;
                *c
            };
            let during = lock(&self.during).take();
            if let Some(f) = during {
                f();
            }
            if let Some((at, t)) = &self.stop_after {
                if n == *at {
                    t.stop();
                }
            }
            let take = match self.fail_at {
                Some((at, k)) if at == n => k,
                _ => inputs.len(),
            };
            for i in &inputs[..take] {
                let s = unsafe {
                    if i.r#type == INPUT_KEYBOARD {
                        let k = i.Anonymous.ki;
                        assert_eq!(k.dwExtraInfo, EVENT_TAG);
                        let sign = if k.dwFlags.contains(KEYEVENTF_KEYUP) { '-' } else { '+' };
                        if k.dwFlags.contains(KEYEVENTF_UNICODE) {
                            format!("{sign}u{:X}", k.wScan)
                        } else {
                            format!("{sign}{:X}", k.wVk.0)
                        }
                    } else {
                        let m = i.Anonymous.mi;
                        assert_eq!(m.dwExtraInfo, EVENT_TAG);
                        if m.dwFlags.contains(MOUSEEVENTF_MOVE) {
                            let px = |v: i32, o: i32, s: i32| (i64::from(v) * i64::from(s) / 65536) as i32 + o;
                            let p = (px(m.dx, DESK.x, DESK.w), px(m.dy, DESK.y, DESK.h));
                            let mut lost = lock(&self.lost_moves);
                            if *lost > 0 {
                                *lost -= 1;
                            } else {
                                *lock(&self.cursor) = p;
                            }
                            format!("m{},{}", p.0, p.1)
                        } else {
                            format!("f{:X}:{}", m.dwFlags.0, m.mouseData as i32)
                        }
                    }
                };
                let v = s == "+56";
                lock(&self.log).push(s);
                if v {
                    if let Some(t) = lock(&self.on_v).as_mut().and_then(|f| f()) {
                        lock(&self.log).push(format!("<{t}>"));
                    }
                }
            }
            take
        }
        fn is_down(&self, vk: VIRTUAL_KEY) -> bool {
            lock(&self.down).contains(&vk.0)
        }
        fn desktop(&self) -> Result<Rect> {
            Ok(DESK)
        }
        fn on_monitor(&self, x: i32, y: i32) -> bool {
            DESK.contains(x, y)
        }
        fn cursor(&self) -> Result<(i32, i32)> {
            Ok(*lock(&self.cursor))
        }
        fn foreground(&self) -> isize {
            let mut f = lock(&self.front);
            if f.len() > 1 { f.remove(0) } else { f.first().copied().unwrap_or(1) }
        }
        fn scan_char(&self, c: char) -> i16 {
            if c.is_ascii_alphanumeric() { c.to_ascii_uppercase() as i16 } else { -1 }
        }
        fn plain_key(&self, c: char) -> Option<(u16, bool)> {
            matches!(c, 'q' | 'Q').then_some((0x51, c == 'Q'))
        }
        fn scan_code(&self, _: u16) -> u32 {
            0
        }
        fn swapped(&self) -> bool {
            false
        }
        fn class(&self, _: isize) -> String {
            self.class.into()
        }
        fn pids(&self, _: isize) -> Vec<u32> {
            vec![PID]
        }
        fn responds(&self, _: isize) -> bool {
            true
        }
    }

    const PID: u32 = 7;

    fn device(fake: Fake) -> (Arc<Fake>, SendInputDevice) {
        pasting(fake, sahte::Board::default(), false)
    }
    fn pasting(fake: Fake, board: sahte::Board, paste: bool) -> (Arc<Fake>, SendInputDevice) {
        let f = Arc::new(fake);
        let ms = Duration::from_millis;
        let cfg = InputConfig { char_gap: ms(0), packet_gap: ms(0), real_keys: true, hold: ms(0), key_hold: ms(0), step_gap: ms(0), modifier_wait: ms(20), drag_time: ms(0), paste };
        let mut d = SendInputDevice::with_os(cfg, Box::new(f.clone()), Box::new(board));
        d.render_wait = ms(30);
        (f, d)
    }
    fn log(f: &Fake) -> String {
        lock(&f.log).join(" ")
    }

    #[test]
    fn mutlak_konum_her_pikselde_tam() {
        for (o, s) in [(0, 1920), (-1920, 4480), (-3, 7), (0, 15360)] {
            for v in o..o + s {
                let a = i64::from(absolute(v, o, s));
                assert!((0..65536).contains(&a));
                assert_eq!((a * i64::from(s) / 65536) as i32 + o, v);
            }
        }
    }

    #[test]
    fn turkce_vekil_cift_satir_ve_sekme() {
        let (f, d) = device(Fake::default());
        d.type_text(&StopToken::new(), "ğİ😀\r\n\t").unwrap();
        assert_eq!(log(&f), "+u11F -u11F +u130 -u130 +uD83D -uD83D +uDE00 -uDE00 +D -D +9 -9");
        assert!(matches!(d.type_text(&StopToken::new(), "a\u{1b}"), Err(Error::Unsupported(_))));
    }

    #[test]
    fn negatif_koordinatta_cift_tik() {
        let (f, d) = device(Fake::default());
        d.click(&StopToken::new(), -1900, -50, Button::Left, 2).unwrap();
        assert_eq!(log(&f), "m-1900,-50 f2:0 f4:0 f2:0 f4:0");
        assert!(matches!(d.click(&StopToken::new(), 9999, 0, Button::Left, 1), Err(Error::Stale(_))));
    }

    #[test]
    fn kaydirma_yonu_ve_surukleme() {
        let (f, d) = device(Fake::default());
        d.scroll(&StopToken::new(), 1, 2, None).unwrap();
        assert_eq!(log(&f), "f800:-120 f800:-120 f1000:120");
        lock(&f.log).clear();
        d.drag(&StopToken::new(), (0, 0), (240, 24)).unwrap();
        let l = log(&f);
        assert!(l.starts_with("m0,0 f2:0 m10,1 ") && l.ends_with("m240,24 f4:0"), "{l}");
    }

    #[test]
    fn kesilen_surukleme_basladigi_yere_birakir() {
        let t = StopToken::new();
        let (f, d) = device(Fake { stop_after: Some((6, t.clone())), ..Default::default() });
        assert_eq!(d.drag(&t, (0, 0), (240, 24)), Err(Error::Stopped));
        let l = log(&f);
        assert!(l.starts_with("m0,0 f2:0 m10,1 ") && l.ends_with(" m0,0 f4:0") && !l.contains("m240,24"), "{l}");
        assert!(lock(&d.held).is_empty());
    }

    #[test]
    fn durdurma_kalan_karakterleri_keser() {
        let t = StopToken::new();
        let (f, d) = device(Fake { stop_after: Some((3, t.clone())), ..Default::default() });
        assert_eq!(d.type_text(&t, "abcdef"), Err(Error::Stopped));
        assert_eq!(log(&f), "+u61 -u61 +u62 -u62 +u63 -u63");
    }

    #[test]
    fn birlesimin_ortasinda_durunca_basililar_birakilir() {
        let t = StopToken::new();
        let (f, d) = device(Fake { stop_after: Some((2, t.clone())), ..Default::default() });
        assert_eq!(d.key(&t, "win+ctrl+a"), Err(Error::Stopped));
        assert_eq!(log(&f), "+5B +A2 +E8 -E8 -A2 -5B", "Win tek basina birakilip Baslat acilmaz");
        assert!(lock(&d.held).is_empty());
    }

    /// Basis ulastiktan sonra dokunulursa "yapilmadi" denmez: surdurulen is ayni tusa ya da dugmeye yeniden basardi.
    #[test]
    fn basis_ulastiktan_sonraki_dokunus_yapilmis_sayilir() {
        let t = StopToken::new();
        let (f, d) = device(Fake { stop_after: Some((1, t.clone())), ..Default::default() });
        assert_eq!(d.key(&t, "enter"), Ok(()));
        assert_eq!(log(&f).split(' ').count(), 2, "{}", log(&f));
        let t = StopToken::new();
        let (f, d) = device(Fake { stop_after: Some((2, t.clone())), ..Default::default() });
        assert_eq!(d.click(&t, 5, 5, Button::Left, 1), Ok(()));
        assert!(log(&f).ends_with("f2:0 f4:0") || log(&f).contains("f4"), "{}", log(&f));
        assert!(lock(&d.held).is_empty());
    }

    #[test]
    fn kalkan_duraklama_yarim_isi_surdurmez() {
        let t = StopToken::new();
        let w = Watch::new(&t).unwrap();
        t.pause();
        t.clear_pause();
        assert_eq!(w.check(), Err(Error::Paused));
    }

    #[test]
    fn eksik_gonderim_hata_verir_ve_birakir() {
        let (f, d) = device(Fake { fail_at: Some((1, 1)), ..Default::default() });
        assert!(matches!(d.type_text(&StopToken::new(), "😀"), Err(Error::Os(_))));
        assert_eq!(log(&f), "+uD83D -uD83D");
        let (f, d) = device(Fake { fail_at: Some((3, 0)), ..Default::default() });
        assert!(matches!(d.key(&StopToken::new(), "ctrl+shift+a"), Err(Error::Os(_))));
        assert_eq!(log(&f), "+A2 +A0 -A0 -A2", "hic basilmayan tus birakilmaz");
    }

    #[test]
    fn kullanici_degistirici_tutuyorsa_hicbir_sey_gitmez() {
        let (f, d) = device(Fake::default());
        lock(&f.down).push(VK_CONTROL.0);
        assert_eq!(d.type_text(&StopToken::new(), "a"), Err(Error::Paused));
        assert_eq!(d.key(&StopToken::new(), "enter"), Err(Error::Paused));
        assert_eq!(log(&f), "");
    }

    #[test]
    fn yazarken_pencere_degisirse_durur() {
        let (f, d) = device(Fake { front: Mutex::new(vec![1, 1, 2]), ..Default::default() });
        assert!(matches!(d.type_text(&StopToken::new(), "abcd"), Err(Error::Stale(_))));
        assert_eq!(log(&f), "+u61 -u61 +u62 -u62");
    }

    #[test]
    fn ctrl_alt_del_gonderilmez() {
        let (f, d) = device(Fake::default());
        assert!(matches!(d.key(&StopToken::new(), "ctrl+alt+sil"), Err(Error::Blocked(_))));
        assert_eq!(log(&f), "");
    }

    #[test]
    fn basarken_gelen_release_all_tusu_basili_birakmaz() {
        let t = StopToken::new();
        let (f, d) = device(Fake::default());
        let d = Arc::new(d);
        let (d2, t2) = (d.clone(), t.clone());
        let (tx, rx) = std::sync::mpsc::channel();
        *lock(&f.during) = Some(Box::new(move || {
            // SendInput surerken baska parcacik durdurup birakmaya calisir.
            t2.stop();
            let h = std::thread::spawn(move || d2.release_all());
            std::thread::sleep(Duration::from_millis(30));
            tx.send(h).unwrap();
        }));
        assert_eq!(d.key(&t, "ctrl+a"), Err(Error::Stopped));
        rx.recv().unwrap().join().unwrap();
        assert_eq!(log(&f), "+A2 -A2");
        assert!(lock(&d.held).is_empty());
    }

    #[test]
    fn birakilamayan_tus_sonraki_islemde_once_birakilir() {
        let (f, d) = device(Fake { fail_at: Some((1, 0)), ..Default::default() });
        lock(&d.held).push(Held::Mouse(MOUSEEVENTF_LEFTDOWN));
        assert!(matches!(d.type_text(&StopToken::new(), "a"), Err(Error::Os(_))));
        assert_eq!(log(&f), "", "birakilamadiysa yeni girdi gitmez");
        d.type_text(&StopToken::new(), "a").unwrap();
        assert_eq!(log(&f), "f4:0 +u61 -u61");
    }

    #[test]
    fn fare_hareketi_en_cok_bir_kez_yinelenir() {
        let (f, d) = device(Fake { lost_moves: Mutex::new(1), ..Default::default() });
        d.click(&StopToken::new(), 50, 50, Button::Left, 1).unwrap();
        assert_eq!(log(&f), "m50,50 m50,50 f2:0 f4:0");
        let (f, d) = device(Fake { lost_moves: Mutex::new(9), ..Default::default() });
        assert!(matches!(d.click(&StopToken::new(), 50, 50, Button::Left, 1), Err(Error::Stale(_))));
        assert_eq!(log(&f), "m50,50 m50,50");
    }

    #[test]
    fn ayrisik_turkce_birlestirilir() {
        let (f, d) = device(Fake::default());
        d.type_text(&StopToken::new(), "I\u{307}s\u{327}").unwrap();
        d.key(&StopToken::new(), "g\u{306}").unwrap();
        assert_eq!(log(&f), "+u130 -u130 +u15F -u15F +u11F -u11F");
    }

    #[test]
    fn duzen_bekleme_bittikten_sonra_okunur() {
        let (f, d) = device(Fake::default());
        lock(&f.down).push(VK_CONTROL.0);
        assert_eq!(d.key(&StopToken::new(), "ctrl+a+b"), Err(Error::Paused), "once kullanici beklenir");
    }

    #[test]
    fn duzendeki_harf_gercek_tusla_gider_ve_yarim_kalirsa_birakilir() {
        let (f, d) = device(Fake::default());
        d.type_text(&StopToken::new(), "qQ").unwrap();
        assert_eq!(*lock(&f.log), ["+51", "-51", "+10", "+51", "-51", "-10"]);
        for (n, want) in [
            (1, vec!["+10", "-10"]),
            (2, vec!["+10", "+51", "-51", "-10"]),
            (3, vec!["+10", "+51", "-51", "-10"]),
        ] {
            let (f, d) = device(Fake { fail_at: Some((1, n)), ..Default::default() });
            assert!(d.type_text(&StopToken::new(), "Q").is_err());
            assert_eq!(*lock(&f.log), want, "{n}");
        }
    }

    /// Panoda "parola" varken yapistirir; `v` hedefin V'ye tepkisidir.
    fn paste_with(
        mut fake: Fake, t: &StopToken, text: &str, v: impl FnMut(&sahte::Board) -> Option<String> + Send + 'static,
    ) -> (String, Result<()>, sahte::Board) {
        let b = sahte::Board::with_text("parola");
        let (b2, mut v) = (b.clone(), v);
        fake.on_v = Mutex::new(Some(Box::new(move || v(&b2))));
        let (f, d) = pasting(fake, b.clone(), true);
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| d.type_text(t, text)))
            .unwrap_or_else(|_| Err(Error::Os("panik".into())));
        d.release_all();
        assert!(lock(&d.held).is_empty());
        (log(&f), r, b)
    }
    fn reads(b: &sahte::Board) -> Option<String> {
        b.read(Some(PID))
    }

    #[test]
    fn uzun_metin_yapistirilir_satir_ve_sekme_tustur() {
        let (l, r, b) = paste_with(Fake::default(), &StopToken::new(), "düştü 😀\nikinci\tq", reads);
        assert_eq!(r, Ok(()));
        assert_eq!(l, "+A2 +56 <düştü 😀> -56 -A2 +D -D +A2 +56 <ikinci> -56 -A2 +9 -9 +51 -51");
        assert_eq!(b.user_text().as_deref(), Some("parola"));
    }

    #[test]
    fn konsolda_ve_guvensiz_panoda_tusla_yazilir() {
        let keys = "+51 -51 +51 -51 +51 -51 +51 -51 +51 -51";
        for class in &NO_PASTE[..2] {
            let (l, r, b) = paste_with(Fake { class, ..Default::default() }, &StopToken::new(), "qqqqq", reads);
            assert_eq!((l.as_str(), r), (keys, Ok(())));
            assert_eq!(b.user_text().as_deref(), Some("parola"));
        }
        let b = sahte::Board::with_text("parola");
        b.lock().content.push((14, vec![1])); // metafile
        let before = b.lock().content.clone();
        let (f, d) = pasting(Fake::default(), b.clone(), true);
        d.type_text(&StopToken::new(), "qqqqq").unwrap();
        assert_eq!(log(&f), keys);
        assert_eq!(b.lock().content, before);
    }

    #[test]
    fn kimse_okumazsa_hata_verir_ve_yeniden_yazmaz() {
        let (l, r, b) = paste_with(Fake::default(), &StopToken::new(), "qqqqq", |_| None);
        assert!(matches!(r, Err(Error::Stale(_))));
        assert_eq!(l, "+A2 +56 -56 -A2");
        assert_eq!(b.user_text().as_deref(), Some("parola"));
        // Pano yoneticisinin okumasi hedef sayilmaz ve metni almaz.
        let (l, r, _) = paste_with(Fake::default(), &StopToken::new(), "qqqqq", |b| b.read(Some(99)));
        assert!(r.is_err() && !l.contains('<'), "{l}");
    }

    #[test]
    fn yapistirirken_her_cikista_pano_geri_gelir() {
        // Ctrl'den sonra durdurma: V hic gitmez.
        let t = StopToken::new();
        let (l, r, b) = paste_with(Fake { stop_after: Some((1, t.clone())), ..Default::default() }, &t, "qqqqq", reads);
        assert_eq!((l.as_str(), r), ("+A2 -A2", Err(Error::Stopped)));
        assert_eq!(b.user_text().as_deref(), Some("parola"));
        // V ile ayni anda duraklatma: tuslar birakilir, hedef eski panoyu goremez.
        let t = StopToken::new();
        let t2 = t.clone();
        let (l, r, b) = paste_with(Fake::default(), &t, "qqqqq", move |_| { t2.pause(); None });
        assert_eq!((l.as_str(), r), ("+A2 +56 -56 -A2", Err(Error::Paused)));
        assert_eq!(b.user_text().as_deref(), Some("parola"));
        // V kabul edilmedi.
        let (l, r, b) = paste_with(Fake { fail_at: Some((2, 0)), ..Default::default() }, &StopToken::new(), "qqqqq", reads);
        assert!(l == "+A2 -A2" && matches!(r, Err(Error::Os(_))));
        assert_eq!(b.user_text().as_deref(), Some("parola"));
        // Pencere degisti: tus gitmez.
        let fake = Fake { front: Mutex::new(vec![1, 2]), ..Default::default() };
        let (l, r, b) = paste_with(fake, &StopToken::new(), "qqqqq", reads);
        assert!(l.is_empty() && matches!(r, Err(Error::Stale(_))));
        assert_eq!(b.user_text().as_deref(), Some("parola"));
        // Panik.
        let (_, r, b) = paste_with(Fake::default(), &StopToken::new(), "qqqqq", |_| panic!("deneme"));
        assert_eq!(r, Err(Error::Os("panik".into())));
        assert_eq!(b.user_text().as_deref(), Some("parola"));
    }

    #[test]
    fn yapistirirken_kullanicinin_kopyaladigi_kalir() {
        let (_, r, b) = paste_with(Fake::default(), &StopToken::new(), "qqqqq", |b| {
            let t = reads(b);
            b.user_copies("yeni kopya");
            t
        });
        assert_eq!(r, Ok(()));
        assert_eq!(b.user_text().as_deref(), Some("yeni kopya"));
    }

    #[test]
    fn type_secret_panoyu_hic_kullanmaz() {
        let b = sahte::Board::with_text("eski pano");
        let before = b.lock().content.clone();
        let (f, d) = pasting(Fake::default(), b.clone(), true);
        d.type_secret(&StopToken::new(), "qqqqqqqqqqqqqqqq").unwrap();
        let sent = log(&f);
        assert_eq!(sent.split("+51 -51").count() - 1, 16, "{sent}");
        assert!(!sent.contains("+A2") && !sent.contains("+56"), "{sent}");
        assert_eq!(b.lock().content, before);
        assert_eq!(d.type_secret(&StopToken::new(), "a\nb"), Err(Error::Unsupported("parolada denetim karakteri olamaz".into())));
    }
}
