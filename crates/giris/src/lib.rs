//! Ekran yakalama (Windows DXGI/GDI, macOS CoreGraphics), fare/klavye ve kullanici nobeti.
//! Butun koordinatlar sanal masaustunun fiziksel pikselidir.

#[cfg(windows)]
mod canli;
#[cfg(windows)]
mod dpi;
#[cfg(windows)]
mod dxgi;
#[cfg(windows)]
mod ekran;
#[cfg(windows)]
mod girdi;
#[cfg(windows)]
mod kanca;
mod kayitci;
#[cfg(windows)]
mod nobet;
#[cfg(windows)]
mod olcek;
#[cfg(windows)]
mod pano;
#[cfg(windows)]
mod tus;

#[cfg(windows)]
pub use ekran::{GdiScreen, JPEG_QUALITY};
#[cfg(windows)]
pub use girdi::{InputConfig, SendInputDevice};
#[cfg(windows)]
pub use kanca::{pause_cause, Guard, PhysicalInput, PhysicalKind, PhysicalLog, SagCtrlOlay};
pub use kayitci::{pencere_sinifi, Basili, Cevirici, Cozum, HamOlay, HamTur, HamTus, KayitDurumu, Kayitci};
#[cfg(windows)]
pub use nobet::{Decision, Event, GuardConfig, GuardLogic};

#[cfg(windows)]
pub(crate) fn os_err(what: &str, e: windows::core::Error) -> ortak::Error {
    ortak::Error::Os(format!("{what}: {e}"))
}
#[cfg(windows)]
pub(crate) fn last_err(what: &str) -> ortak::Error {
    os_err(what, windows::core::Error::from_win32())
}

#[cfg(not(windows))]
mod unix;
#[cfg(not(windows))]
pub use unix::{
    pause_cause, Decision, Event, GdiScreen, Guard, GuardConfig, GuardLogic, InputConfig,
    PhysicalInput, PhysicalKind, PhysicalLog, SendInputDevice, JPEG_QUALITY,
};
