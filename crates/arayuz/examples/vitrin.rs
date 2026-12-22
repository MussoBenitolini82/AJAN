//! Parcalari sirayla gosterir: `cargo run -p arayuz --example vitrin`
//! Kendiliginden hicbir seyi onaylamaz, girdi gondermez; onay kartlarina yalniz kullanici cevap verir.
use arayuz::{Shape, Status, Tone, Ui, UiConfig, UiEvent, UiParts};
use giris::Guard;
use ortak::{Confirm, ConfirmRequest, Element, GuardState, Mode, Rect, StopToken};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

fn element(no: u32, x: i32, y: i32) -> Element {
    Element {
        no,
        role: "button".into(),
        name: format!("Öğe {no}"),
        value: None,
        rect: Rect { x, y, w: 120, h: 32 },
        enabled: true,
        focused: false,
        password: false,
        hwnd: 0,
        runtime_id: vec![],
        acts: vec![],
    }
}

fn main() -> ortak::Result<()> {
    let stop = StopToken::new();
    let guard = Guard::start(stop.clone())?;
    let (tx, events) = mpsc::channel();
    let tx = Mutex::new(tx);
    let on_event = Box::new(move |e: UiEvent| {
        println!("olay: {e:?}");
        let _ = tx.lock().unwrap().send(e);
    });
    let cfg = UiConfig { place_file: None, mode: Mode::Guide, ..Default::default() };
    let ui = Ui::start_with(UiParts { stop: stop.clone(), physical: guard.physical(), on_event }, cfg)?;
    println!("goruntuden dislandi: {}, kisayol hatasi: {:?}", ui.capture_excluded(), ui.hotkey_error());

    // Olaylari uygulamanin yapacagi gibi isle.
    let quit = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (ui2, stop2, quit2) = (ui.clone(), stop.clone(), quit.clone());
    std::thread::spawn(move || {
        for e in events {
            match e {
                UiEvent::ResumeByUser => stop2.resume_by_user(),
                UiEvent::ModeRequest(m) => ui2.set_mode(m),
                UiEvent::Command(c) => ui2.say(&format!("Alındı: {c}")),
                UiEvent::Quit => quit2.store(true, std::sync::atomic::Ordering::SeqCst),
                _ => {}
            }
        }
    });
    let wait = |s: f32| {
        let end = std::time::Instant::now() + Duration::from_secs_f32(s);
        while std::time::Instant::now() < end && !quit.load(std::sync::atomic::Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(50));
        }
    };

    println!("1) cubuk ve durumlar");
    ui.show_bar();
    for s in [Status::Ready, Status::Working, Status::Listening] {
        ui.set_status(s);
        wait(2.0);
    }
    ui.say("Dosya açılıyor");
    wait(2.0);
    println!("   acilis suresi: {:?}", ui.last_show());
    ui.set_status(Status::Ready);
    ui.say("");

    println!("2) hedef gostergesi");
    for (x, y, name) in [(700, 400, "Kaydet"), (1100, 650, "Gönder"), (500, 700, "Öğe 3")] {
        let before = ui.show_target(Rect { x, y, w: 140, h: 40 }, name);
        println!("   eylemden once onerilen bekleme: {before:?}");
        wait(1.4);
    }

    println!("3) numaralar");
    let list: Vec<_> = (0..24).map(|i| element(i as u32 + 1, 500 + (i % 4) * 170, 350 + (i / 4) * 40)).collect();
    ui.show_numbers(&list);
    wait(4.0);
    ui.hide_numbers();

    println!("4) sekiller");
    ui.draw(vec![
        Shape::Box { rect: Rect { x: 500, y: 380, w: 300, h: 120 }, tone: Tone::Accent },
        Shape::Circle { x: 1000, y: 440, r: 60, tone: Tone::Ok },
        Shape::Arrow { from: (820, 620), to: (960, 490), tone: Tone::Warn },
        Shape::Label { x: 760, y: 630, text: "Buraya tıkla".into(), tone: Tone::Warn },
    ]);
    wait(4.0);
    ui.clear();

    println!("5) onay kartlari (sen cevapla)");
    let ask = |title: &str, detail: String, needs_click| {
        let req = ConfirmRequest { title: title.into(), detail, needs_click, siradan: false };
        println!("   {title}: {}", ui.ask(&req, &stop, Duration::from_secs(20)));
    };
    ask("Mesaj gönderilsin mi?", "Kime: Ayşe Yılmaz\nMetin: \"Toplantı 15:00'te, görüşürüz.\"".into(), true);
    ask("Gizli karakterli metin", "dosya\u{202E}fdp.exe adlı dosya\tsilinecek\u{200B}".into(), false);
    let long = (1..=60).map(|i| format!("{i}. satır: silinecek dosya rapor_{i}.docx")).collect::<Vec<_>>().join("\n");
    ask("60 dosya silinsin mi?", long, true);

    if stop.state() != GuardState::Stopped {
        println!("6) 20 sn serbest: kisayolu, tepsi menusunu, Durdur/Devam'i dene");
    }
    wait(20.0);
    ui.shutdown();
    Ok(())
}
