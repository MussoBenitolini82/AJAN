//! Cagiran is parcacigini gecici olarak fiziksel piksele alir.
//! DeskDive `desktop/win32/gdi.rs` dosyasindan uyarlandi (MIT, DeskDive contributors).
use crate::last_err;
use ortak::{Rect, Result};
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub(crate) struct PhysicalPixels(DPI_AWARENESS_CONTEXT);

impl PhysicalPixels {
    pub(crate) fn enter() -> Result<Self> {
        let old = unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        if old.0.is_null() {
            return Err(last_err("SetThreadDpiAwarenessContext"));
        }
        Ok(Self(old))
    }

    /// Sanal masaustunun tamami; sol ust kosesi negatif olabilir.
    pub(crate) fn desktop(&self) -> Rect {
        unsafe {
            Rect {
                x: GetSystemMetrics(SM_XVIRTUALSCREEN),
                y: GetSystemMetrics(SM_YVIRTUALSCREEN),
                w: GetSystemMetrics(SM_CXVIRTUALSCREEN),
                h: GetSystemMetrics(SM_CYVIRTUALSCREEN),
            }
        }
    }
}

impl Drop for PhysicalPixels {
    fn drop(&mut self) {
        unsafe { SetThreadDpiAwarenessContext(self.0) };
    }
}
