//! macOS / Unix arayuz arka ucu: yerel bildirim, onay penceresi ve etkilesimli komut dongusu.
use crate::{Mark, Shape, Status, UiConfig, UiEvent, UiParts};
use ortak::{Confirm, ConfirmRequest, Element, GuardState, Mode, Result, StopToken};
use std::io::{BufRead, Write};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[cfg(target_os = "macos")]
fn osascript_kacis(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', " ")
}

struct Inner {
    events: mpsc::Sender<UiEvent>,
    stop: StopToken,
    mode: Mutex<Mode>,
    status: Mutex<Status>,
    duyuru: std::sync::OnceLock<Duyuru>,
}
type Duyuru = Box<dyn Fn(&str, bool) + Send + Sync>;

#[derive(Clone)]
pub struct Ui(Arc<Inner>, bool);

impl Ui {
    pub fn start(parts: UiParts) -> Result<Ui> {
        Self::start_with(parts, UiConfig::default())
    }

    pub fn start_with(parts: UiParts, cfg: UiConfig) -> Result<Ui> {
        let (tx, rx) = mpsc::channel::<UiEvent>();
        let on_event = parts.on_event;
        std::thread::Builder::new()
            .name("arayuz-olay".into())
            .spawn(move || {
                for ev in rx {
                    crate::olay_ver(&on_event, ev);
                }
            })
            .map_err(|e| ortak::Error::Os(e.to_string()))?;
        Ok(Ui(Arc::new(Inner {
            events: tx,
            stop: parts.stop,
            mode: Mutex::new(cfg.mode),
            status: Mutex::new(Status::Ready),
            duyuru: Default::default(),
        }), false))
    }

    pub fn shutdown(&self) {}

    pub fn show_bar(&self) {
        let tx = self.0.events.clone();
        let _ = std::thread::Builder::new().name("ajan-cli".into()).spawn(move || {
            println!("AJAN (macOS/Unix komut modu). Cikmak icin `quit` yazin.");
            let stdin = std::io::stdin();
            let mut stdout = std::io::stdout();
            loop {
                print!("> ");
                let _ = stdout.flush();
                let mut satir = String::new();
                match stdin.lock().read_line(&mut satir) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        let t = satir.trim();
                        if t.is_empty() {
                            continue;
                        }
                        if t == "quit" || t == "exit" {
                            let _ = tx.send(UiEvent::Quit);
                            break;
                        }
                        let _ = tx.send(UiEvent::Command(t.to_string()));
                    }
                }
            }
        });
    }

    pub fn hide_bar(&self) {}
    pub fn yield_focus(&self) {}

    pub fn set_status(&self, s: Status) {
        *self.0.status.lock().unwrap_or_else(|e| e.into_inner()) = s;
    }

    pub fn say(&self, text: &str) {
        if !text.trim().is_empty() {
            println!("{text}");
        }
    }

    /// Ayni cubugun, soylenerek sorulan (`true`) ya da yazilan istege ait tutamaci: `notify` bunu sesli cevaba bildirir.
    pub fn istek_icin(&self, soylendi: bool) -> Ui {
        Ui(self.0.clone(), soylendi)
    }
    pub fn soylendi(&self) -> bool {
        self.1
    }

    pub fn duyuru_bagla(&self, f: impl Fn(&str, bool) + Send + Sync + 'static) {
        let _ = self.0.duyuru.set(Box::new(f));
    }

    pub fn set_izleme(&self, _on: bool, _pencere: Option<isize>) {}
    pub fn ekrana_bak(&self, _yer: ortak::Rect, _goruntu: bool) {}

    pub fn notify(&self, text: &str) {
        if let Some(d) = self.0.duyuru.get() {
            d(text, self.1);
        }
        println!("{text}");
        #[cfg(target_os = "macos")]
        {
            let kisa: String = text.chars().take(180).collect();
            let betik = format!(
                "display notification \"{}\" with title \"AJAN\"",
                osascript_kacis(&kisa)
            );
            let _ = std::process::Command::new("osascript").args(["-e", &betik]).output();
        }
    }

    pub fn set_mode(&self, m: Mode) {
        *self.0.mode.lock().unwrap_or_else(|e| e.into_inner()) = m;
    }

    pub fn dinleme_goster(&self, _sure: Duration, _seviye: f32) {}
    pub fn dinleme_bitti(&self) {}
    pub fn set_canli(&self, _kip: u8) {}
    pub fn set_is(&self, _on: bool) {}
    pub fn onizleme(&self, _metin: &str) {}
    /// Komut cubugu yalniz Windows'ta var.
    pub fn web_komutu(&self, _komut: &str) {}
    pub fn set_chat_mode(&self, _on: bool) {}
    pub fn set_hotkey(&self, _combo: Option<&str>) {}
    pub fn hotkey_error(&self) -> Option<String> {
        None
    }
    pub fn capture_excluded(&self) -> bool {
        false
    }
    pub fn last_show(&self) -> Option<Duration> {
        None
    }
    pub fn show_target(&self, _at: impl Into<Mark>, _label: &str) -> Duration {
        Duration::ZERO
    }
    pub fn show_step(&self, _at: Option<ortak::Rect>, _label: &str, _click: bool) -> Duration {
        Duration::ZERO
    }
    pub fn end_step(&self) {}
    pub fn show_numbers(&self, _elements: &[Element]) {}
    pub fn hide_numbers(&self) {}
    pub fn draw(&self, _shapes: Vec<Shape>) {}
    pub fn clear(&self) {}
}

/// Programin ciktisi; sure dolunca ya da durdurulunca program kapatilir ve cevap sayilmaz.
#[cfg(any(target_os = "macos", test))]
fn cevap(mut komut: std::process::Command, sure: Duration, durdu: &dyn Fn() -> bool) -> Option<String> {
    use std::io::Read;
    use std::time::Instant;
    let mut c = komut.stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn().ok()?;
    let bas = Instant::now();
    let durum = loop {
        match c.try_wait() {
            Ok(Some(d)) => break d,
            Ok(None) if bas.elapsed() < sure && !durdu() => std::thread::sleep(Duration::from_millis(100)),
            _ => {
                let _ = c.kill();
                let _ = c.wait();
                return None;
            }
        }
    };
    let mut m = String::new();
    c.stdout.take()?.read_to_string(&mut m).ok()?;
    (durum.success() && !durdu()).then_some(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cevap_durdurulunca_ve_sure_dolunca_gecmez() {
        let sh = |k: &str| {
            let mut c = std::process::Command::new("sh");
            c.args(["-c", k]);
            c
        };
        use std::time::Instant;
        let sn = Duration::from_secs;
        assert_eq!(cevap(sh("echo evet"), sn(10), &|| false).as_deref(), Some("evet\n"));
        assert_eq!(cevap(sh("echo evet"), sn(10), &|| true), None);
        let bas = Instant::now();
        assert_eq!(cevap(sh("sleep 20; echo evet"), Duration::from_millis(300), &|| false), None);
        assert!(bas.elapsed() < sn(5));
    }
}

impl Confirm for Ui {
    fn ask(&self, req: &ConfirmRequest, stop: &StopToken, timeout: Duration) -> bool {
        let durdu = || stop.state() == GuardState::Stopped || self.0.stop.state() == GuardState::Stopped;
        if durdu() {
            return false;
        }
        #[cfg(target_os = "macos")]
        {
            let baslik = osascript_kacis(&req.title);
            let detay = osascript_kacis(&req.detail);
            let betik = format!(
                "button returned of (display dialog \"{detay}\" with title \"{baslik}\" buttons {{\"Reddet\", \"İzin Ver\"}} default button \"Reddet\" giving up after {})",
                timeout.as_secs().max(1)
            );
            let mut komut = std::process::Command::new("osascript");
            komut.args(["-e", &betik]);
            cevap(komut, timeout, &durdu).is_some_and(|c| c.trim() == "İzin Ver")
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (req, timeout);
            false
        }
    }
}
