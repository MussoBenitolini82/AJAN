//! GDI ile ekran ve tek pencere yakalama. Goruntu diske yazilmaz.
//! DIB kismi DeskDive `desktop/win32/gdi.rs` dosyasindan uyarlandi (MIT, DeskDive contributors).
use crate::dpi::PhysicalPixels;
use crate::dxgi;
use crate::olcek::{fit, View};
use crate::{last_err, os_err};
use jpeg_encoder::{ColorType, Encoder};
use ortak::{Error, Frame, Rect, Result, Screen, Target, WindowInfo};
use std::ffi::c_void;
use std::sync::mpsc;
use std::time::Duration;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
use windows::Win32::System::Threading::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const JPEG_QUALITY: u8 = 75;
/// Yanit vermeyen pencerede PrintWindow sonsuza dek bekleyebilir.
const WINDOW_TIMEOUT: Duration = Duration::from_secs(2);
/// PrintWindow'un dokunmadigi pikselleri taniyan dolgu.
const UNDRAWN: u8 = 0xA5;

/// `ortak::Screen`'in GDI uygulamasi. Durum tutmaz.
#[derive(Debug, Clone, Copy, Default)]
pub struct GdiScreen;

impl GdiScreen {
    pub fn new() -> Self {
        Self
    }
}

impl Screen for GdiScreen {
    fn capture(&self, target: &Target, max_edge: u32) -> Result<Frame> {
        if max_edge == 0 {
            return Err(Error::Unsupported("max_edge 0 olamaz".into()));
        }
        match target {
            Target::Monitor(index) => {
                let _px = PhysicalPixels::enter()?;
                let region = *monitor_rects()?
                    .get(*index as usize)
                    .ok_or_else(|| Error::NotFound(format!("monitor {index}")))?;
                let part = Rect { x: 0, y: 0, ..region };
                if let Some(Ok(frame)) = dxgi::capture_region(region, part, |buf, stride| {
                    encode_bgra(buf, stride, part, region, max_edge)
                }) {
                    return Ok(frame);
                }
                let dib = Dib::new(region.w, region.h)?;
                unsafe { BitBlt(dib.dc, 0, 0, region.w, region.h, dib.screen, region.x, region.y, SRCCOPY) }
                    .map_err(|e| os_err("BitBlt", e))?;
                encode(&dib, part, region, max_edge)
            }
            Target::Window(w) => {
                if let Some(frame) = try_dxgi_window_with(w, |buf, stride, part, seen| {
                    encode_bgra(buf, stride, part, seen, max_edge)
                })? {
                    return Ok(frame);
                }
                let w = w.clone();
                run_window_thread(move || capture_window(&w, max_edge))
            }
        }
    }

    fn capture_hash(&self, target: &Target) -> Result<Option<(Rect, u64)>> {
        match target {
            Target::Monitor(index) => {
                let _px = PhysicalPixels::enter()?;
                let region = *monitor_rects()?
                    .get(*index as usize)
                    .ok_or_else(|| Error::NotFound(format!("monitor {index}")))?;
                let part = Rect { x: 0, y: 0, ..region };
                if let Some(hash) = dxgi::capture_region(region, part, |buf, stride| {
                    hash_bgra(buf, stride, part)
                }) {
                    return Ok(Some((region, hash)));
                }
                let dib = Dib::new(region.w, region.h)?;
                unsafe { BitBlt(dib.dc, 0, 0, region.w, region.h, dib.screen, region.x, region.y, SRCCOPY) }
                    .map_err(|e| os_err("BitBlt", e))?;
                Ok(Some((region, hash_bgra(dib.pixels(), dib.w * 4, part))))
            }
            Target::Window(w) => {
                if let Some(res) = try_dxgi_window_with(w, |buf, stride, part, seen| {
                    Ok((seen, hash_bgra(buf, stride, part)))
                })? {
                    return Ok(Some(res));
                }
                let w = w.clone();
                run_window_thread(move || capture_window_hash(&w))
            }
        }
    }

    /// Birincil monitor her zaman 0; kalanlar soldan saga, yukaridan asagi.
    fn monitors(&self) -> Result<Vec<Rect>> {
        let _px = PhysicalPixels::enter()?;
        monitor_rects()
    }
}

fn rect(r: RECT) -> Rect {
    Rect { x: r.left, y: r.top, w: r.right - r.left, h: r.bottom - r.top }
}

fn monitor_rects() -> Result<Vec<Rect>> {
    unsafe extern "system" fn each(m: HMONITOR, _: HDC, _: *mut RECT, out: LPARAM) -> BOOL {
        let out = &mut *(out.0 as *mut Vec<(bool, Rect)>);
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if GetMonitorInfoW(m, &mut info).as_bool() {
            out.push((info.dwFlags & MONITORINFOF_PRIMARY == 0, rect(info.rcMonitor)));
        }
        TRUE
    }
    let mut found: Vec<(bool, Rect)> = Vec::new();
    let ok = unsafe { EnumDisplayMonitors(None, None, Some(each), LPARAM(&mut found as *mut _ as isize)) };
    if !ok.as_bool() || found.is_empty() {
        return Err(last_err("EnumDisplayMonitors"));
    }
    found.sort_by_key(|(secondary, r)| (*secondary, r.x, r.y));
    Ok(found.into_iter().map(|(_, r)| r).collect())
}

/// Surecin olusturma zamani; okunamazsa 0 (WindowInfo'da da 0 ise esit sayilir).
fn start_time(pid: u32) -> u64 {
    unsafe {
        let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return 0 };
        let mut t = [FILETIME::default(); 4];
        let [a, b, c, d] = &mut t;
        let ok = GetProcessTimes(p, a, b, c, d).is_ok();
        let _ = CloseHandle(p);
        if ok { (u64::from(t[0].dwHighDateTime) << 32) | u64::from(t[0].dwLowDateTime) } else { 0 }
    }
}

/// Pencere hala ayni surecin gorunur penceresi mi; degilse Stale.
fn same_window(w: &WindowInfo) -> Result<HWND> {
    let hwnd = HWND(w.hwnd as *mut c_void);
    let stale = |s: &str| Err(Error::Stale(s.into()));
    unsafe {
        let mut pid = 0;
        if !IsWindow(hwnd).as_bool() || GetWindowThreadProcessId(hwnd, Some(&mut pid)) == 0 {
            return stale("pencere kapandi");
        }
        if pid != w.pid || start_time(pid) != w.start_time {
            return stale("pencere baska bir surece ait");
        }
        if IsIconic(hwnd).as_bool() {
            return stale("pencere simge durumunda");
        }
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut cloaked as *mut _ as *mut c_void, 4);
        if !IsWindowVisible(hwnd).as_bool() || cloaked != 0 {
            return stale("pencere gorunmuyor");
        }
    }
    Ok(hwnd)
}

/// (PrintWindow'un cizdigi dikdortgen, gorunmez kenarliklar atilmis dikdortgen)
fn window_rects(hwnd: HWND) -> Result<(Rect, Rect)> {
    let (mut full, mut seen) = (RECT::default(), RECT::default());
    unsafe {
        GetWindowRect(hwnd, &mut full).map_err(|_| Error::Stale("pencere kapandi".into()))?;
        let dwm = DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut seen as *mut _ as *mut c_void,
            size_of::<RECT>() as u32,
        );
        let mut both = RECT::default();
        if dwm.is_err() || !IntersectRect(&mut both, &full, &seen).as_bool() {
            both = full;
        }
        Ok((rect(full), rect(both)))
    }
}

fn rects_intersect(a: Rect, b: Rect) -> bool {
    a.x < b.x + b.w && a.x + a.w > b.x && a.y < b.y + b.h && a.y + a.h > b.y
}

fn run_window_thread<T: Send + 'static>(f: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    // Ayri parcacik: pencere donarsa cagiran en cok WINDOW_TIMEOUT bekler.
    // Donmus pencere cozulene dek parcacik kalir; art arda bakislar onlari yigmasin.
    static SUREN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    struct Sayac;
    impl Drop for Sayac {
        fn drop(&mut self) {
            SUREN.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
        }
    }
    let suren = SUREN.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let sayac = Sayac;
    if suren >= 8 {
        return Err(Error::Timeout);
    }
    let (tx, rx) = mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name("giris-pencere".into())
        .spawn(move || {
            let _sayac = sayac;
            let _ = tx.send(f());
        })
        .map_err(|e| Error::Os(e.to_string()))?;
    match rx.recv_timeout(WINDOW_TIMEOUT) {
        Ok(r) => r,
        Err(mpsc::RecvTimeoutError::Timeout) => Err(Error::Timeout),
        Err(_) => Err(Error::Os("pencere yakalama parcacigi coktu".into())),
    }
}

/// On plandaki ve ustu baska bir surecin penceresiyle ortulmeyen pencereyi DXGI ile yakalar.
/// Herhangi bir belirsizlikte `Ok(None)` doner ve `PrintWindow` yedegine dusulur.
fn try_dxgi_window_with<T>(
    w: &WindowInfo,
    f: impl FnOnce(&[u8], usize, Rect, Rect) -> Result<T>,
) -> Result<Option<T>> {
    let _px = PhysicalPixels::enter()?;
    let hwnd = same_window(w)?;
    if unsafe { IsHungAppWindow(hwnd) }.as_bool() {
        return Err(Error::Timeout);
    }
    if unsafe { GetForegroundWindow() } != hwnd {
        return Ok(None);
    }
    let (_, seen) = window_rects(hwnd)?;
    if seen.is_empty() {
        return Err(Error::Stale("pencere bos".into()));
    }
    let monitors = monitor_rects()?;
    let Some(m) = monitors.into_iter().find(|m| dxgi::rect_contains(*m, seen)) else {
        return Ok(None);
    };
    let my_pid = std::process::id();
    unsafe {
        let mut cur = GetWindow(hwnd, GW_HWNDPREV).unwrap_or_default();
        while !cur.0.is_null() {
            if IsWindowVisible(cur).as_bool() && !IsIconic(cur).as_bool() {
                let mut pid = 0u32;
                GetWindowThreadProcessId(cur, Some(&mut pid));
                if pid != 0 && pid != my_pid {
                    let mut cloaked = 0u32;
                    let _ = DwmGetWindowAttribute(
                        cur,
                        DWMWA_CLOAKED,
                        &mut cloaked as *mut _ as *mut c_void,
                        4,
                    );
                    if cloaked == 0 {
                        if let Ok((_, r)) = window_rects(cur) {
                            if !r.is_empty() && rects_intersect(r, seen) {
                                return Ok(None);
                            }
                        }
                    }
                }
            }
            cur = GetWindow(cur, GW_HWNDPREV).unwrap_or_default();
        }
    }
    let Some(part) = dxgi::translate_to_monitor(m, seen) else {
        return Ok(None);
    };
    let Some(Ok(out)) = dxgi::capture_region(m, part, |buf, stride| f(buf, stride, part, seen)) else {
        return Ok(None);
    };
    if window_rects(same_window(w)?)?.1 != seen || unsafe { GetForegroundWindow() } != hwnd {
        return Ok(None);
    }
    Ok(Some(out))
}

fn capture_window_dib(w: &WindowInfo) -> Result<(Dib, Rect, Rect)> {
    let _px = PhysicalPixels::enter()?;
    let hwnd = same_window(w)?;
    if unsafe { IsHungAppWindow(hwnd) }.as_bool() {
        return Err(Error::Timeout);
    }
    let (full, seen) = window_rects(hwnd)?;
    if seen.is_empty() {
        return Err(Error::Stale("pencere bos".into()));
    }
    let dib = Dib::new(full.w, full.h)?;
    // PW_RENDERFULLCONTENT (2): GPU ile cizen pencereler de gelir. BitBlt'e geri dusulmez,
    // cunku o, ustteki baska pencereleri sizdirir.
    dib.fill(UNDRAWN);
    if !unsafe { PrintWindow(hwnd, dib.dc, PRINT_WINDOW_FLAGS(2)) }.as_bool() {
        same_window(w)?;
        return Err(last_err("PrintWindow"));
    }
    // Cizim sirasinda pencere degistiyse piksel eslemesi yanlis olur.
    if window_rects(same_window(w)?)? != (full, seen) {
        return Err(Error::Stale("pencere yakalama sirasinda tasindi".into()));
    }
    let drawn = drawn_size(hwnd, &dib);
    // Bolge fiziksel, cizim daha kucuk olabilir: oran korundugu icin esleme bozulmaz.
    let sx = |v: i32| (i64::from(v) * i64::from(drawn.0) / i64::from(full.w)) as i32;
    let sy = |v: i32| (i64::from(v) * i64::from(drawn.1) / i64::from(full.h)) as i32;
    let (x, y) = (sx(seen.x - full.x), sy(seen.y - full.y));
    let (right, bottom) = (sx(seen.x - full.x + seen.w), sy(seen.y - full.y + seen.h));
    let part = Rect { x, y, w: (right - x).max(1), h: (bottom - y).max(1) };
    Ok((dib, part, seen))
}

fn capture_window(w: &WindowInfo, max_edge: u32) -> Result<Frame> {
    let (dib, part, seen) = capture_window_dib(w)?;
    encode(&dib, part, seen, max_edge)
}

fn capture_window_hash(w: &WindowInfo) -> Result<Option<(Rect, u64)>> {
    let (dib, part, seen) = capture_window_dib(w)?;
    Ok(Some((seen, hash_bgra(dib.pixels(), dib.w * 4, part))))
}

/// DPI bilmeyen pencereyi PrintWindow olceklemeden, mantiksal boyutunda sol uste cizer.
fn drawn_size(hwnd: HWND, dib: &Dib) -> (i32, i32) {
    let full = (dib.w as i32, dib.h as i32);
    let mut r = RECT::default();
    unsafe {
        let old = SetThreadDpiAwarenessContext(GetWindowDpiAwarenessContext(hwnd));
        let ok = GetWindowRect(hwnd, &mut r).is_ok();
        if !old.0.is_null() {
            SetThreadDpiAwarenessContext(old);
        }
        let r = rect(r);
        let smaller = ok && !r.is_empty() && r.w <= full.0 && r.h < full.1;
        // Son satira dokunulduysa tam boyda cizilmis demektir.
        let last_row = &dib.pixels()[(dib.h - 1) * dib.w * 4..];
        if smaller && last_row.iter().all(|&b| b == UNDRAWN) { (r.w, r.h) } else { full }
    }
}

static SON_JPEG: std::sync::Mutex<Option<(u64, u32, Rect, u32, u32, Vec<u8>)>> =
    std::sync::Mutex::new(None);

fn hash_bgra(data: &[u8], stride: usize, part: Rect) -> u64 {
    View {
        data,
        stride,
        x: part.x as usize,
        y: part.y as usize,
        w: part.w as usize,
        h: part.h as usize,
    }
    .hash()
}

/// `part`: DIB icindeki alan; `region`: bunun ekrandaki fiziksel yeri.
fn encode(dib: &Dib, part: Rect, region: Rect, max_edge: u32) -> Result<Frame> {
    encode_bgra(dib.pixels(), dib.w * 4, part, region, max_edge)
}

fn encode_bgra(data: &[u8], stride: usize, part: Rect, region: Rect, max_edge: u32) -> Result<Frame> {
    let view = View {
        data,
        stride,
        x: part.x as usize,
        y: part.y as usize,
        w: part.w as usize,
        h: part.h as usize,
    };
    let hash = view.hash();
    {
        let guard = SON_JPEG.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((h, e, r, w, ht, jpeg)) = guard.as_ref() {
            if *h == hash && *e == max_edge && *r == region {
                return Ok(Frame { jpeg: jpeg.clone(), width: *w, height: *ht, region, hash });
            }
        }
    }
    // JPEG'in kendi siniri 65535.
    let (w, h) = fit(view.w, view.h, (max_edge as usize).min(65_535));
    let small = view.scaled(w, h);
    let mut jpeg = Vec::with_capacity(w * h / 4);
    Encoder::new(&mut jpeg, JPEG_QUALITY)
        .encode(&small, w as u16, h as u16, ColorType::Bgra)
        .map_err(|e| Error::Os(format!("jpeg: {e}")))?;
    {
        let mut guard = SON_JPEG.lock().unwrap_or_else(|e| e.into_inner());
        *guard = Some((hash, max_edge, region, w as u32, h as u32, jpeg.clone()));
    }
    Ok(Frame { jpeg, width: w as u32, height: h as u32, region, hash })
}

/// Ustten alta 32 bit DIB. DC'ler yalniz sahibi olan parcacikta kullanilir.
struct Dib {
    screen: HDC,
    dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    bits: *mut u8,
    w: usize,
    h: usize,
}

impl Dib {
    fn new(w: i32, h: i32) -> Result<Self> {
        if w <= 0 || h <= 0 || i64::from(w) * i64::from(h) * 4 > i64::from(i32::MAX) {
            return Err(Error::Unsupported(format!("goruntu boyutu {w}x{h}")));
        }
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        unsafe {
            let mut d = Dib {
                screen: GetDC(None),
                dc: HDC::default(),
                bitmap: HBITMAP::default(),
                previous: HGDIOBJ::default(),
                bits: std::ptr::null_mut(),
                w: w as usize,
                h: h as usize,
            };
            if d.screen.is_invalid() {
                return Err(last_err("GetDC"));
            }
            d.dc = CreateCompatibleDC(d.screen);
            if d.dc.is_invalid() {
                return Err(last_err("CreateCompatibleDC"));
            }
            let mut bits = std::ptr::null_mut();
            d.bitmap = CreateDIBSection(d.screen, &info, DIB_RGB_COLORS, &mut bits, None, 0)
                .map_err(|e| os_err("CreateDIBSection", e))?;
            d.bits = bits.cast();
            d.previous = SelectObject(d.dc, d.bitmap);
            if d.bits.is_null() || d.previous.is_invalid() {
                return Err(last_err("SelectObject"));
            }
            Ok(d)
        }
    }

    fn fill(&self, byte: u8) {
        unsafe { std::ptr::write_bytes(self.bits, byte, self.w * self.h * 4) };
    }

    fn pixels(&self) -> &[u8] {
        unsafe {
            // Bekleyen GDI cizimi bitmeden bellege bakilmaz.
            let _ = GdiFlush();
            std::slice::from_raw_parts(self.bits, self.w * self.h * 4)
        }
    }
}

impl Drop for Dib {
    fn drop(&mut self) {
        unsafe {
            if !self.previous.is_invalid() {
                SelectObject(self.dc, self.previous);
            }
            if !self.bitmap.is_invalid() {
                let _ = DeleteObject(self.bitmap);
            }
            if !self.dc.is_invalid() {
                let _ = DeleteDC(self.dc);
            }
            if !self.screen.is_invalid() {
                ReleaseDC(None, self.screen);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_bgra_onbellek_ayni_karede_yeniden_kodlamaz() {
        let (w, h) = (16i32, 16i32);
        let stride = w as usize * 4;
        let mut buf = vec![0u8; stride * h as usize];
        for y in 0..h as usize {
            for x in 0..w as usize {
                let i = y * stride + x * 4;
                buf[i] = (x * 15) as u8;
                buf[i + 1] = (y * 15) as u8;
                buf[i + 2] = ((x + y) * 7) as u8;
                buf[i + 3] = 255;
            }
        }
        let part = Rect { x: 0, y: 0, w, h };
        let region = Rect { x: 100, y: 200, w, h };

        let f1 = encode_bgra(&buf, stride, part, region, 16).unwrap();
        let f2 = encode_bgra(&buf, stride, part, region, 16).unwrap();
        assert!(!f1.jpeg.is_empty());
        assert_eq!(f1.hash, f2.hash);
        assert_eq!(f1.width, f2.width);
        assert_eq!(f1.height, f2.height);
        assert_eq!(f1.region, f2.region);
        assert_eq!(f1.jpeg, f2.jpeg);

        // Farkli max_edge yeni kodlama uretir.
        let f3 = encode_bgra(&buf, stride, part, region, 8).unwrap();
        assert_eq!(f3.hash, f1.hash);
        assert_eq!((f3.width, f3.height), (8, 8));
        assert_ne!(f3.jpeg, f1.jpeg);

        // Farkli pikseller yeni kare uretir.
        for b in &mut buf[..stride * 4] {
            *b ^= 0xFF;
        }
        let f4 = encode_bgra(&buf, stride, part, region, 16).unwrap();
        assert_ne!(f4.hash, f1.hash);
        assert_ne!(f4.jpeg, f1.jpeg);
    }
}
