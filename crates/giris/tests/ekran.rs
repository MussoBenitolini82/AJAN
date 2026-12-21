//! Yakalama testleri. Girdi gonderilmez, goruntu saklanmaz; testin kucuk penceresi bir an gorunur.
mod ortak_pencere;
use giris::GdiScreen;
use ortak::{Error, Frame, Rect, Screen, Target};
use ortak_pencere::Win;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const PM: DPI_AWARENESS_CONTEXT = DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2;

fn pixel(f: &Frame, x: u32, y: u32) -> [u8; 3] {
    let rgb = jpeg_decoder::Decoder::new(&f.jpeg[..]).decode().unwrap();
    let i = ((y * f.width + x) * 3) as usize;
    [rgb[i], rgb[i + 1], rgb[i + 2]]
}
fn red([r, _, b]: [u8; 3]) -> bool {
    r > 200 && b < 60
}
fn blue([r, _, b]: [u8; 3]) -> bool {
    b > 200 && r < 60
}

#[test]
fn monitor_yakalama_boyut_ve_bolge() {
    let s = GdiScreen::new();
    let m = s.monitors().unwrap();
    assert_eq!((m[0].x, m[0].y), (0, 0), "birincil monitorun kosesi (0,0)'dir");
    let f = s.capture(&Target::Monitor(0), 1280).unwrap();
    assert_eq!(f.region, m[0]);
    assert_eq!(f.width.max(f.height), 1280.min(m[0].w.max(m[0].h) as u32));
    assert!(f.jpeg.starts_with(&[0xFF, 0xD8]));
    assert!(matches!(s.capture(&Target::Monitor(99), 1280), Err(Error::NotFound(_))));
    assert!(s.capture(&Target::Monitor(0), 0).is_err());
}

#[test]
fn pencere_ustundekini_sizdirmaz() {
    let r = Rect { x: 40, y: 40, w: 160, h: 80 };
    let below = Win::color(r, PM);
    let above = Win::color(Rect { x: 0, y: 30, w: 120, h: 100 }, PM); // sag yarisi alttakinin solunu orter
    let s = GdiScreen::new();
    let f = s.capture(&Target::Window(below.info()), 1000).unwrap();
    assert_eq!((f.region, f.width, f.height), (r, 160, 80));
    for x in [2, 40, 70] {
        assert!(red(pixel(&f, x, 40)), "x={x}");
    }
    for x in [90, 157] {
        assert!(blue(pixel(&f, x, 40)), "x={x}");
    }
    assert_eq!(s.capture(&Target::Window(below.info()), 80).unwrap().hash, f.hash, "ozet olcekten bagimsiz");
    drop(above);
}

#[test]
fn dpi_bilmeyen_pencerede_esleme_dogru() {
    let win = Win::color(Rect { x: 40, y: 200, w: 160, h: 80 }, DPI_AWARENESS_CONTEXT_UNAWARE);
    let f = GdiScreen::new().capture(&Target::Window(win.info()), 1000).unwrap();
    let (w, h) = (f.width, f.height);
    println!("bolge {:?}", f.region);
    assert!(red(pixel(&f, 2, h / 2)) && red(pixel(&f, w / 2 - 8, h - 3)));
    assert!(blue(pixel(&f, w / 2 + 8, 2)) && blue(pixel(&f, w - 3, h - 3)), "goruntu bolgeyi doldurmuyor");
}

#[test]
fn bayat_pencereler() {
    let win = Win::color(Rect { x: 40, y: 320, w: 160, h: 80 }, PM);
    let s = GdiScreen::new();
    let stale = |i| matches!(s.capture(&Target::Window(i), 500), Err(Error::Stale(_)));
    let mut i = win.info();
    i.start_time += 1;
    assert!(stale(i), "pid yeniden kullanilmis");
    let mut i = win.info();
    i.pid += 4;
    assert!(stale(i), "baska surec");
    unsafe { let _ = ShowWindowAsync(win.h(), SW_HIDE); }
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert!(stale(win.info()), "gizli");
    unsafe { let _ = ShowWindowAsync(win.h(), SW_SHOWMINNOACTIVE); }
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert!(stale(win.info()), "simge durumunda");
    let i = win.info();
    drop(win);
    assert!(stale(i), "kapali");
}
