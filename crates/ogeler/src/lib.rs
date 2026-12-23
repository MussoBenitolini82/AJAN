//! Masaustu pencereleri (`WinDesktop`) ve erisilebilirlik ogeleri (`UiaElements`).
//! Windows'ta UI Automation, macOS'ta Accessibility API kullanilir.

#[cfg(windows)]
mod ac;
#[cfg(windows)]
mod adlar;
#[cfg(windows)]
mod isci;
#[cfg(windows)]
mod pencere;
#[cfg(windows)]
mod secim;
#[cfg(windows)]
mod uia;

#[cfg(all(windows, test))]
mod canli_testler;

#[cfg(windows)]
pub use ac::uygulama_adlari;
#[cfg(windows)]
pub use pencere::WinDesktop;
#[cfg(windows)]
pub use uia::UiaElements;

/// NUL sonlu UTF-16.
#[cfg(windows)]
pub(crate) fn genis(s: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    s.as_ref().encode_wide().chain([0]).collect()
}

#[cfg(not(windows))]
mod unix;
#[cfg(not(windows))]
pub use unix::{UiaElements, WinDesktop};

#[cfg(not(windows))]
pub fn uygulama_adlari() -> Vec<String> {
    vec![]
}
