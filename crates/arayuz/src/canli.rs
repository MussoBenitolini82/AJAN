//! Gercek pencerelerle denemeler. Pencereler ekranin disinda acilir, odak almaz, masaustune girdi
//! gonderilmez; yalniz kendi kartimiza sahte pencere iletisi postalanir.
use crate::cizim::*;
use crate::cubuk::{draw, Button, Look};
use crate::kart::{self, Choice, Face, View};
use crate::katman::{film, render};
use crate::pencere::App;
use crate::yerlesim::*;
use crate::{Shape, Status, Tone, Ui, UiConfig, UiParts};
use giris::PhysicalLog;
use ortak::{Confirm, ConfirmRequest, Mode, Rect, StopToken};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

fn request(detail: &str, needs_click: bool) -> ConfirmRequest {
    ConfirmRequest { title: "Silinsin mi?".into(), detail: detail.into(), needs_click, siradan: false }
}

fn wait_card() -> HWND {
    let end = Instant::now() + Duration::from_secs(5);
    while Instant::now() < end {
        if let Ok(h) = unsafe { FindWindowW(kart::CLASS, None) } {
            if unsafe { IsWindowVisible(h) }.as_bool() {
                return h;
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("kart acilmadi");
}
fn post(h: HWND, msg: u32, wp: usize, (x, y): (i32, i32)) {
    unsafe { PostMessageW(h, msg, WPARAM(wp), LPARAM(((y as isize) << 16) | x as isize)).unwrap() };
}

/// Kart penceresi sinif adiyla araniyor: kart acan testler sirayla calisir.
pub(crate) static KART: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn sahte_iletiler_onaylatamaz() {
    let _tek = KART.lock().unwrap_or_else(|e| e.into_inner());
    let stop = StopToken::new();
    let parts = UiParts { stop: stop.clone(), physical: PhysicalLog::default(), on_event: Box::new(|_| {}) };
    let cfg = UiConfig { hotkey: None, place_file: None, tray: false, offscreen: true, ..Default::default() };
    let ui = Ui::start_with(parts, cfg).unwrap();
    ui.show_bar();
    let end = Instant::now() + Duration::from_secs(5);
    while ui.last_show().is_none() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(5));
    }
    let shown = ui.last_show().expect("cubuk acilmadi");
    println!("cubugun ilk acilisi: {shown:?}, goruntuden dislandi: {}", ui.capture_excluded());
    assert!(ui.capture_excluded());

    let calm = StopToken::new();
    let (u, c) = (ui.clone(), calm.clone());
    let first = std::thread::spawn(move || u.ask(&request("a.txt", false), &c, Duration::from_millis(1500)));
    let h = wait_card();
    assert_ne!(unsafe { GetForegroundWindow() }, h, "kart odak calmaz");
    // Ayni anda ikinci istek beklemeden reddedilir.
    let t = Instant::now();
    assert!(!ui.ask(&request("b", false), &calm, Duration::from_secs(5)));
    assert!(t.elapsed() < Duration::from_millis(200));

    std::thread::sleep(Duration::from_millis(450));
    let mut r = RECT::default();
    unsafe { GetClientRect(h, &mut r).unwrap() };
    let allow = (r.right * 3 / 4, r.bottom - r.bottom / 8);
    for _ in 0..3 {
        post(h, WM_LBUTTONDOWN, 1, allow);
        post(h, WM_LBUTTONUP, 0, allow);
    }
    // Odagi "Izin ver"e tasiyip Enter ve Bosluk.
    post(h, WM_KEYDOWN, VK_TAB.0.into(), (0, 0));
    post(h, WM_KEYDOWN, VK_RETURN.0.into(), (0, 0));
    post(h, WM_KEYDOWN, VK_SPACE.0.into(), (0, 0));
    std::thread::sleep(Duration::from_millis(150));
    assert!(unsafe { IsWindow(h) }.as_bool(), "kart acik kalir");
    assert!(!first.join().unwrap(), "sure dolunca hayir");

    // Durdurma bekleyen istegi hemen kapatir.
    let (u, c) = (ui.clone(), calm.clone());
    let second = std::thread::spawn(move || u.ask(&request("c", true), &c, Duration::from_secs(30)));
    let h = wait_card();
    let t = Instant::now();
    stop.stop();
    assert!(!second.join().unwrap());
    assert!(t.elapsed() < Duration::from_millis(500));
    assert!(!ui.ask(&request("d", true), &calm, Duration::from_secs(30)), "durmusken sorulmaz");
    stop.resume_by_user();

    // Pencere disaridan kapanirsa hayir.
    let (u, c) = (ui.clone(), calm.clone());
    let third = std::thread::spawn(move || u.ask(&request("e", true), &c, Duration::from_secs(30)));
    let end = Instant::now() + Duration::from_secs(5);
    let mut next = wait_card();
    while next == h && Instant::now() < end {
        next = wait_card();
    }
    post(next, WM_CLOSE, 0, (0, 0));
    assert!(!third.join().unwrap());

    ui.shutdown();
    assert!(!ui.ask(&request("f", true), &calm, Duration::from_secs(30)), "arayuz kapali");
    assert_eq!(stop.state(), ortak::GuardState::Ready, "istenen kapanis durdurma degildir");
}

/// Kendi cizimlerimizi dosyaya yazar (ekran yakalamaz): ARAYUZ_RESIM=klasor, `--ignored`.
#[test]
#[ignore = "goz denetimi icin"]
fn resimler() {
    let Some(dir) = std::env::var_os("ARAYUZ_RESIM").map(std::path::PathBuf::from) else { return };
    let g = Gfx::new().unwrap();
    let save = |name: &str, d: &Dib| {
        let mut out = format!("P6\n{} {}\n255\n", d.w, d.h).into_bytes();
        for p in d.pixels().chunks(4) {
            let back = 128 * (255 - u32::from(p[3])) / 255;
            out.extend([p[2], p[1], p[0]].map(|c| (u32::from(c) + back).min(255) as u8));
        }
        std::fs::write(dir.join(format!("{name}.ppm")), out).unwrap();
    };
    for (tag, t, dpi) in [("koyu", DARK, 96), ("acik", LIGHT, 144), ("koyu2", DARK, 192)] {
        let l = bar_layout(dpi, line_height(dpi));
        for (i, status, note, hover) in [
            (0, Status::Ready, "", None),
            (1, Status::Stopped, "Kısayol alınamadı: Ctrl+Alt+Boşluk başka bir programda kullanılıyor, başka birini seç", None),
            (2, Status::Listening, "", Some(Button::Stop)),
        ] {
            let d = Dib::new(l.w, l.h).unwrap();
            g.paint(d.dc, l.w, l.h, |p| {
                draw(&g, p, &t, &l, &Look { status, mode: Mode::Guide, chat_mode: false, note, hover, dpi })
            })
            .unwrap();
            save(&format!("cubuk_{tag}_{i}"), &d);
        }
        let long = (1..40).map(|i| format!("{i}. rapor_şubat_ğüıöç.docx silinecek\n")).collect::<String>();
        for (i, detail, read) in [(0, "Kime: Ayşe\nDosya: a\u{202E}fdp.exe\tson 😀", true), (1, long.as_str(), false)] {
            let f = Face::new(&g, &request(detail, i == 1), Some("Ctrl+Alt+Boşluk"), dpi, 1040).unwrap();
            let d = Dib::new(f.layout.w, f.layout.h).unwrap();
            let v = View { scroll: 0, read, hover: None, focus: Choice::Deny, active: i == 0 };
            g.paint(d.dc, d.w, d.h, |p| f.draw(p, &t, &v)).unwrap();
            save(&format!("kart_{tag}_{i}"), &d);
        }
        let area = Rect { x: 0, y: 0, w: 900, h: 500 };
        let s = [Screen { area, work: area, dpi }];
        let items: Vec<_> = (0..14).map(|i| (i as u32 + 1, Rect { x: 60 + i % 4 * 180, y: 40 + i / 4 * 50, w: 90, h: 24 })).collect();
        let mut shapes: Vec<_> = items.iter().map(|(_, r)| Shape::Box { rect: *r, tone: Tone::Ok }).collect();
        shapes.extend([
            Shape::Circle { x: 500, y: 350, r: 50, tone: Tone::Stop },
            Shape::Arrow { from: (200, 420), to: (440, 360), tone: Tone::Warn },
            Shape::Label { x: 60, y: 420, text: "Buraya tıkla".into(), tone: Tone::Warn },
        ]);
        let (d, _) = render(&g, &badges(&items, &s), &shapes, &s).unwrap().unwrap();
        save(&format!("katman_{tag}"), &d);
        for (i, d) in film(&g, "Tıklıyor: Kaydet", &s[0], &t).iter().enumerate() {
            save(&format!("imlec_{tag}_{i:02}"), d);
        }
        save(&format!("simge_{tag}"), &icon_image(&g, dpi as i32 / 6));
    }
}
/// Pencereleri bu parcacikta kurar.
pub(crate) fn local_app() -> std::rc::Rc<App> {
    let cfg = UiConfig { hotkey: None, place_file: None, tray: false, offscreen: true, ..Default::default() };
    let ((tx, rx), (events, _)) = (std::sync::mpsc::channel(), std::sync::mpsc::channel());
    drop(tx);
    App::build(App::parts(StopToken::new(), PhysicalLog::default(), cfg, rx, events, Default::default())).unwrap()
}

/// Ada gorunumuyle, ekranda.
pub(crate) fn ekranda_app() -> std::rc::Rc<App> {
    let cfg = UiConfig { hotkey: None, place_file: None, tray: false, ada: true, ..Default::default() };
    let ((tx, rx), (events, _)) = (std::sync::mpsc::channel(), std::sync::mpsc::channel());
    drop(tx);
    App::build(App::parts(StopToken::new(), PhysicalLog::default(), cfg, rx, events, Default::default())).unwrap()
}

#[test]
fn yazi_alani_ayarlari_yerlesir() {
    let app = local_app();
    unsafe {
        let edit = GetWindow(app.bar.get().unwrap().hwnd, GW_CHILD).unwrap();
        assert_ne!(SendMessageW(edit, WM_GETFONT, WPARAM(0), LPARAM(0)).0, 0, "yazi tipi");
        SetWindowTextW(edit, windows::core::w!("ğüşiöçİı")).unwrap();
        let mut b = [0u16; 32];
        let n = GetWindowTextW(edit, &mut b) as usize;
        assert_eq!(String::from_utf16_lossy(&b[..n]), "ğüşiöçİı");
    }
}

/// Yazi alaninin kendi cizimi; ekran yakalanmaz.
#[test]
#[ignore = "goz denetimi icin"]
fn yazi_alani() {
    let Some(dir) = std::env::var_os("ARAYUZ_RESIM").map(std::path::PathBuf::from) else { return };
    let app = local_app();
    app.bar.get().unwrap().show(&app, false);
    unsafe {
        let bar = app.bar.get().unwrap().hwnd;
        let edit = GetWindow(bar, GW_CHILD).unwrap();
        SetWindowTextW(edit, windows::core::w!("Şu ığdır ğüşiöç dosyasını aç 😀")).unwrap();
        let mut r = RECT::default();
        GetClientRect(edit, &mut r).unwrap();
        let d = Dib::new(r.right, r.bottom).unwrap();
        SendMessageW(edit, WM_PAINT, WPARAM(d.dc.0 as usize), LPARAM(0));
        let mut out = format!("P6\n{} {}\n255\n", d.w, d.h).into_bytes();
        d.pixels().chunks(4).for_each(|p| out.extend([p[2], p[1], p[0]]));
        std::fs::write(dir.join("yazi.ppm"), out).unwrap();
    }
}
fn icon_image(g: &Gfx, size: i32) -> Dib {
    let d = Dib::new(size, size).unwrap();
    draw_icon(g, &d, 0x4C8DFF, 0xFFFFFF).unwrap();
    d
}
