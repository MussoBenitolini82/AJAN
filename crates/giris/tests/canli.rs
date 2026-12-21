//! GERCEK girdi gonderir; yalniz testin kendi penceresine. Sahibi basindayken elle calistirilir:
//! Panoyu kullanir ve geri konmasini denetler; pano icerigi yazdirilmaz.
//! cargo test -p giris --release --test canli -- --ignored --nocapture
mod ortak_pencere;
use giris::{Guard, InputConfig, SendInputDevice};
use ortak::{Button, Input, Rect, StopToken};
use ortak_pencere::Win;
use std::time::{Duration, Instant};
use windows::core::w;
use windows::Win32::Foundation::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

fn text(win: &Win) -> String {
    let mut b = vec![0u16; 8192];
    let n = unsafe { GetWindowTextW(win.h(), &mut b) } as usize;
    String::from_utf16_lossy(&b[..n]).replace("\r\n", "\n").replace('\r', "\n")
}

/// Panodaki bicimler ve metin; karsilastirma icindir, hicbir yere yazilmaz.
fn clipboard() -> (Vec<u32>, Option<Vec<u8>>) {
    unsafe {
        while OpenClipboard(None).is_err() {
            std::thread::sleep(Duration::from_millis(5));
        }
        let (mut formats, mut f) = (vec![], EnumClipboardFormats(0));
        while f != 0 {
            let mut name = [0u16; 64];
            let n = GetClipboardFormatNameW(f, &mut name).max(0) as usize;
            // Geri koyarken eklenen gecmis isaretleri ve atilan OLE tutamaci fark sayilmaz.
            let skip = ["CanIncludeInClipboardHistory", "CanUploadToCloudClipboard", "DataObject"];
            if !skip.contains(&String::from_utf16_lossy(&name[..n]).as_str()) {
                formats.push(f);
            }
            f = EnumClipboardFormats(f);
        }
        formats.sort();
        let text = GetClipboardData(13).ok().map(|h| {
            let m = HGLOBAL(h.0);
            let t = std::slice::from_raw_parts(GlobalLock(m).cast::<u8>(), GlobalSize(m)).to_vec();
            let _ = GlobalUnlock(m);
            t
        });
        let _ = CloseClipboard();
        (formats, text)
    }
}

#[test]
#[ignore = "gercek fare/klavye girdisi gonderir"]
fn kendi_penceresine_yazar_tiklar_durur() {
    let r = Rect { x: 200, y: 200, w: 700, h: 400 };
    let style = WS_POPUP | WS_BORDER | WINDOW_STYLE((ES_MULTILINE | ES_AUTOVSCROLL | ES_WANTRETURN) as u32);
    let win = Win::new(w!("RICHEDIT50W"), WS_EX_TOPMOST, style, r, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let token = StopToken::new();
    let guard = Guard::start(token.clone()).unwrap();
    guard.set_active(true);
    let (x, y) = r.center();
    let ours = || unsafe { WindowFromPoint(POINT { x, y }) == win.h() };
    assert!(ours(), "pencere ortulu; girdi gonderilmedi");
    SendInputDevice::default().click(&token, x, y, Button::Left, 1).unwrap();
    std::thread::sleep(Duration::from_millis(200));
    let front = || unsafe { GetForegroundWindow() == win.h() };
    assert!(front(), "pencere one gelmedi; klavye girdisi gonderilmedi");

    let sample = "Çığ düştü, şöför İzmir'e ğüöı 😀 (a+b)=7;\n\tsatır @ € \"son\" ".repeat(2);
    // Yapistirma: tam metin, hizli, pano eski haliyle.
    let before = clipboard();
    let d = SendInputDevice::default();
    let long: String = "Çığ düştü, şöför İzmir'e ğüöı 😀 ".chars().cycle().take(400).collect();
    for (name, sample) in [("400 karakter", &long), ("satirli", &sample)] {
        for _ in 0..5 {
            assert!(front());
            d.key(&token, "ctrl+a").and_then(|_| d.key(&token, "sil")).unwrap();
            let t = Instant::now();
            d.type_text(&token, sample).unwrap();
            let took = t.elapsed();
            std::thread::sleep(Duration::from_millis(100));
            assert!(text(&win) == **sample, "{name}: metin ayni degil");
            assert!(clipboard() == before, "{name}: pano geri konmadi");
            println!("yapistirma, {name}: {} ms", took.as_millis());
            // Uzun surduyse pano guvenli bulunmayip tusla yazilmistir.
            assert!(name != "400 karakter" || took < Duration::from_millis(300), "yavas; panoda resim/dosya/Office icerigi mi var?");
        }
    }

    for gap in [15, 8, 4, 2, 0] {
        let d = SendInputDevice::new(InputConfig { char_gap: Duration::from_millis(gap), paste: false, ..Default::default() });
        let mut good = 0;
        let t = Instant::now();
        for _ in 0..3 {
            assert!(front());
            let r = d
                .key(&token, "ctrl+a")
                .and_then(|_| d.key(&token, "sil"))
                .and_then(|_| d.type_text(&token, &sample));
            if let Err(e) = r {
                // Gercek dokunus varsa duraklama dogrudur; yoksa yanlis alarmdir.
                panic!("{gap} ms: {e:?}; son fiziksel girdi: {:?}", guard.physical().last().map(|p| (p.kind, p.at.elapsed())));
            }
            std::thread::sleep(Duration::from_millis(300));
            good += u32::from(text(&win) == sample);
        }
        println!("{gap:>2} ms: {good}/3 dogru, {:.1} s", t.elapsed().as_secs_f32());
        assert!(gap < 4 || good == 3, "varsayilan hiz guvenilir degil");
    }
    assert!(token.check().is_ok(), "kendi girdimiz duraklatmamali");

    // Etiketsiz iki Esc: kullanici sayilir, durdurmali.
    assert!(front());
    let esc = |flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VK_ESCAPE, dwFlags: flags, ..Default::default() } },
    };
    let tap = [esc(KEYBD_EVENT_FLAGS(0)), esc(KEYEVENTF_KEYUP)];
    let size = size_of::<INPUT>() as i32;
    unsafe { SendInput(&tap, size) };
    std::thread::sleep(Duration::from_millis(100));
    let t = Instant::now();
    unsafe { SendInput(&tap, size) };
    while token.check() != Err(ortak::Error::Stopped) {
        assert!(t.elapsed() < Duration::from_secs(1), "iki Esc durdurmadi");
        std::thread::yield_now();
    }
    println!("iki Esc -> dur: {:?}", t.elapsed());
    assert!(guard.physical().last().is_none(), "enjekte girdi fiziksel sayilmamali");
}
