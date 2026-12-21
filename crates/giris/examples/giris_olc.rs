//! Sure olcumu: yalniz sayilari yazar; goruntu saklanmaz, girdi gonderilmez.
//! cargo run -p giris --release --example olc
use giris::{Decision, Event, GdiScreen, Guard, GuardConfig, GuardLogic};
use ortak::{Screen, StopToken, Target, WindowInfo};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, FILETIME};
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::*;

fn report(name: &str, n: usize, mut f: impl FnMut() -> Option<Duration>) {
    let mut t: Vec<Duration> = (0..n).filter_map(|_| f()).collect();
    if t.is_empty() {
        return println!("{name:<34} olculemedi");
    }
    t.sort();
    let at = |p: usize| t[(t.len() * p / 100).min(t.len() - 1)].as_secs_f64() * 1000.0;
    println!("{name:<34} p50 {:>8.3} ms  p95 {:>8.3} ms  ({}/{n})", at(50), at(95), t.len());
}

fn foreground() -> Option<WindowInfo> {
    unsafe {
        let h = GetForegroundWindow();
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut t = [FILETIME::default(); 4];
        let [a, b, c, d] = &mut t;
        let ok = GetProcessTimes(p, a, b, c, d);
        let _ = CloseHandle(p);
        ok.ok()?;
        Some(WindowInfo {
            hwnd: h.0 as isize,
            pid,
            start_time: (u64::from(t[0].dwHighDateTime) << 32) | u64::from(t[0].dwLowDateTime),
            exe: String::new(),
            title: String::new(),
            rect: Default::default(),
            foreground: true,
            elevated: false,
        })
    }
}

fn main() {
    let s = GdiScreen::new();
    println!("monitorler: {:?}", s.monitors());
    let timed = |target: &Target, edge: u32| {
        let t = Instant::now();
        s.capture(target, edge).ok().map(|_| t.elapsed())
    };
    for edge in [1280, 1568, u32::MAX] {
        let name = if edge == u32::MAX { "monitor 0, tam boy".into() } else { format!("monitor 0, {edge}") };
        report(&name, 30, || timed(&Target::Monitor(0), edge));
    }
    if let Some(w) = foreground() {
        let w = Target::Window(w);
        if let Ok(f) = s.capture(&w, 1280) {
            println!("ondeki pencere {}x{}", f.region.w, f.region.h);
        }
        report("ondeki pencere, 1280", 20, || timed(&w, 1280));
    }

    let token = StopToken::new();
    match Guard::start(token.clone()) {
        // Gercek tus gonderilmeden olculebilen kisim: kanca parcaciginin uyanma gidis donusu.
        Ok(g) => report("kanca parcacigi gidis-donus", 200, || g.ping(Duration::from_secs(1))),
        Err(e) => println!("nobet baslamadi: {e}"),
    }
    let esc = [Event::Down(0x1B), Event::Up(0x1B), Event::Down(0x1B)];
    report("iki Esc karari + jeton", 200, || {
        let (mut l, token) = (GuardLogic::new(GuardConfig::default()), StopToken::new());
        let t = Instant::now();
        for e in esc {
            if l.observe(e, false, true, 1) == Decision::Stop {
                token.stop();
            }
        }
        token.check().is_err().then(|| t.elapsed())
    });
}
