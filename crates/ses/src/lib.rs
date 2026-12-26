//! Ses: mikrofondan ve hoparlorden dinleme, konusmayi yaziya cevirme (whisper.cpp) ve cevabi sesli okuma.
//! Hicbir ses kaydi diske yazilmaz.
pub mod kayit;
#[cfg(windows)]
mod dalga;
#[cfg(windows)]
mod ema;
pub mod konus;
pub mod sistem_sesi;
pub mod yazi;
