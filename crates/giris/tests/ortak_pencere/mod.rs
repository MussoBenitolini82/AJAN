//! Testlerin kendi penceresi: ayri parcacikta mesaj dongusu.
#![allow(dead_code)]
use ortak::{Rect, WindowInfo};
use std::ffi::c_void;
use std::sync::mpsc;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, LoadLibraryW};
use windows::Win32::System::Threading::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub struct Win {
    pub hwnd: isize,
    tid: u32,
    thread: Option<std::thread::JoinHandle<()>>,
}

/// Sol yarisi kirmizi, sag yarisi mavi.
unsafe extern "system" fn proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if m != WM_PAINT {
        return DefWindowProcW(h, m, wp, lp);
    }
    let mut ps = PAINTSTRUCT::default();
    let dc = BeginPaint(h, &mut ps);
    let mut r = RECT::default();
    let _ = GetClientRect(h, &mut r);
    let mid = (r.left + r.right) / 2;
    for (part, color) in [(RECT { right: mid, ..r }, 0x0000FF), (RECT { left: mid, ..r }, 0xFF0000)] {
        let b = CreateSolidBrush(COLORREF(color));
        FillRect(dc, &part, b);
        let _ = DeleteObject(b);
    }
    let _ = EndPaint(h, &ps);
    LRESULT(0)
}

impl Win {
    pub fn new(class: PCWSTR, ex: WINDOW_EX_STYLE, style: WINDOW_STYLE, r: Rect, dpi: DPI_AWARENESS_CONTEXT) -> Self {
        let (tx, rx) = mpsc::channel();
        let (class, dpi) = (class.0 as usize, dpi.0 as usize);
        let thread = std::thread::spawn(move || unsafe {
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT(dpi as *mut c_void));
            let _ = LoadLibraryW(w!("Msftedit.dll"));
            let module = GetModuleHandleW(None).unwrap();
            let wc = WNDCLASSW {
                lpfnWndProc: Some(proc),
                hInstance: module.into(),
                lpszClassName: w!("GirisTest"),
                ..Default::default()
            };
            RegisterClassW(&wc);
            let h = CreateWindowExW(ex, PCWSTR(class as *const u16), w!("giris testi"), style, r.x, r.y, r.w, r.h,
                None, None, module, None).unwrap();
            let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
            let _ = UpdateWindow(h);
            tx.send((h.0 as isize, GetCurrentThreadId())).unwrap();
            let mut m = MSG::default();
            while GetMessageW(&mut m, None, 0, 0).0 > 0 {
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }
            let _ = DestroyWindow(h);
        });
        let (hwnd, tid) = rx.recv().unwrap();
        // Ilk kare masaustu birlestiricisine ulassin.
        std::thread::sleep(std::time::Duration::from_millis(250));
        Win { hwnd, tid, thread: Some(thread) }
    }

    /// Odak almayan, renkli kucuk pencere.
    pub fn color(r: Rect, dpi: DPI_AWARENESS_CONTEXT) -> Self {
        Self::new(w!("GirisTest"), WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST, WS_POPUP, r, dpi)
    }

    pub fn h(&self) -> HWND {
        HWND(self.hwnd as *mut c_void)
    }

    pub fn info(&self) -> WindowInfo {
        let mut t = [FILETIME::default(); 4];
        let [a, b, c, d] = &mut t;
        unsafe { GetProcessTimes(GetCurrentProcess(), a, b, c, d).unwrap() };
        WindowInfo {
            hwnd: self.hwnd,
            pid: std::process::id(),
            start_time: (u64::from(t[0].dwHighDateTime) << 32) | u64::from(t[0].dwLowDateTime),
            exe: String::new(),
            title: String::new(),
            rect: Rect::default(),
            foreground: false,
            elevated: false,
        }
    }
}

impl Drop for Win {
    fn drop(&mut self) {
        unsafe { let _ = PostThreadMessageW(self.tid, WM_QUIT, WPARAM(0), LPARAM(0)); }
        let _ = self.thread.take().unwrap().join();
    }
}
