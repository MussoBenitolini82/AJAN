use super::*;
use std::time::{Duration, Instant};

const HD: Olcu = Olcu { w: 1920, h: 1080, dpi: 96 };
const EKRAN: Rect = Rect { x: 0, y: 0, w: 1920, h: 1080 };

fn yeni() -> Akis {
    Akis { acik: true, ..Akis::default() }
}

#[test]
fn seritler_cercevedir_ust_uste_binmez() {
    for o in [HD, Olcu { w: 3840, h: 2160, dpi: 192 }, Olcu { w: 1080, h: 1920, dpi: 120 }, Olcu { w: 90, h: 60, dpi: 192 }] {
        let s = o.seritler();
        let alan: i32 = s.iter().map(|r| r.w * r.h).sum();
        let ic = (o.w - 2 * o.derin()).max(0) * (o.h - 2 * o.derin()).max(0);
        assert_eq!(alan, o.w * o.h - ic, "{o:?}");
        assert!(s.iter().all(|r| r.x >= 0 && r.y >= 0 && r.x + r.w <= o.w && r.y + r.h <= o.h));
        assert!(!s.iter().any(|r| r.contains(o.w / 2, o.h / 2)) || o.w < 200, "ortayi kaplamaz");
    }
}
#[test]
fn cam_kalin_ve_saydam_ici_bos() {
    for o in [HD, Olcu { w: 3840, h: 2160, dpi: 192 }] {
        let k = (o.dpi / 96) as i32;
        let a = |x, y| o.cam(x, y).0[3];
        for (x, y) in [(o.w / 2, 11 * k), (11 * k, o.h / 2), (o.w - 11 * k, o.h / 2), (o.w / 2, o.h - 11 * k)] {
            assert!((0.36..0.64).contains(&a(x, y)), "govde yari saydam: {}", a(x, y));
        }
        // Ic cizgi govdeden parlak ve daha dolu.
        let (cizgi, govde) = (o.cam(o.w / 4, 21 * k).0, o.cam(o.w / 4, 11 * k).0);
        assert!(cizgi[3] > 0.66 && cizgi[1] > govde[1] + 0.24, "{cizgi:?} {govde:?}");
        assert!(a(o.w / 2, 24 * k) < 0.26 && a(o.w / 2, 34 * k) == 0.0, "golge soner");
        assert_eq!(a(o.w / 2, o.h / 2), 0.0);
        // Yuvarlak ic kose: kosede cam kenardan daha derine iner.
        assert!(a(26 * k, 26 * k) > 0.36 && a(26 * k, o.h / 2) < 0.26);
    }
}
#[test]
fn serit_disinda_gorunen_piksel_kalmaz() {
    for dpi in [96, 120, 144, 192, 240] {
        let o = Olcu { w: 1600, h: 900, dpi };
        let d = o.derin();
        for i in 0..400 {
            assert!(o.cam(d + i, d).0[3] < 0.01 && o.cam(d, d + i).0[3] < 0.01, "{dpi}: {i}");
        }
    }
}
#[test]
fn piksel_on_carpimli_kalir_ve_yansima_dolasir() {
    let o = Olcu { w: 640, h: 400, dpi: 96 };
    for r in o.seritler() {
        let s = Serit::new(&o, r);
        let kare = |faz| {
            let mut d = s.taban.clone();
            s.yaz(&o, faz, &mut d);
            d
        };
        let (a, b) = (kare(0.0), kare(0.2));
        assert!(a.chunks(4).chain(b.chunks(4)).all(|p| p[..3].iter().all(|c| *c <= p[3].saturating_add(1))), "renk alfayi gecemez");
        assert!(a != b && kare(1.0) == a, "tam turda basa doner");
        let fark = a.iter().zip(&s.taban).map(|(x, t)| x.abs_diff(*t)).max().unwrap();
        assert!((10..=120).contains(&fark), "yansima hafif: {fark}");
        // Golgede yansima yok.
        for (i, _) in s.guc.iter().enumerate().filter(|(_, g)| **g == 0) {
            assert_eq!(a[i * 4..i * 4 + 4], s.taban[i * 4..i * 4 + 4]);
        }
        // Birikmez: ayni kareyi eski karenin ustune yazmak ayni sonucu verir.
        let mut c = b.clone();
        s.yaz(&o, 0.0, &mut c);
        assert_eq!(c, a);
    }
}
#[test]
fn yansima_cevrede_sureklidir() {
    let s: Vec<Serit> = HD.seritler().into_iter().map(|r| Serit { r, taban: vec![], guc: vec![] }).collect();
    let [ust, alt, sol, sag] = &s[..] else { panic!() };
    let yakin = |a: f32, b: f32| (a - b).rem_euclid(1.0).min((b - a).rem_euclid(1.0)) < 0.02;
    assert!(yakin(ust.yol(&HD, 1919), sag.yol(&HD, 0)));
    assert!(yakin(sag.yol(&HD, sag.r.h - 1), alt.yol(&HD, 1919)));
    assert!(yakin(alt.yol(&HD, 0), sol.yol(&HD, sol.r.h - 1)));
    assert!(yakin(sol.yol(&HD, 0), ust.yol(&HD, 0)));
    for i in 0..1000 {
        let (a, b) = (yansima(i as f32 / 1000.0), yansima((i + 1) as f32 / 1000.0));
        assert!((0..4).all(|k| a[k].abs_diff(b[k]) <= 4 && a[k] <= a[3]), "{i}: {a:?} {b:?}");
    }
}
#[test]
fn okuma_belirir_kalir_soner() {
    let mut a = yeni();
    assert_eq!((a.adim(0), a.bekle(0, 0.0)), (0.0, None), "bosta zamanlayici yok");
    a.bakis = Some(1000);
    assert_eq!(a.adim(1000), 0.0);
    assert_eq!(a.bekle(1000, 0.0), Some(HIZLI_MS));
    let yari = a.adim(1160);
    assert!((0.3..0.7).contains(&yari));
    assert_eq!(a.adim(1400), 1.0);
    assert_eq!(a.bekle(1400, 1.0), Some(SAKIN_MS));
    assert_eq!(a.adim(1000 + KAL_MS - 1), 1.0);
    let t = 1000 + KAL_MS;
    assert_eq!(a.adim(t), 1.0, "sonme oldugu yerden baslar");
    let yari = a.adim(t + 325);
    assert!((0.3..0.7).contains(&yari));
    assert_eq!(a.adim(t + 700), 0.0);
    assert_eq!(a.bekle(t + 700, 0.0), None);
}
#[test]
fn art_arda_okumada_yanip_sonmez() {
    let mut a = yeni();
    a.bakis = Some(0);
    a.adim(0);
    for t in (0..20_000u64).step_by(50) {
        if t % 2000 == 0 {
            a.bakis = Some(t);
        }
        let v = a.adim(t);
        assert!(t < 400 || v == 1.0, "{t}: {v}");
    }
    // Sonerken yeni okuma gelirse sicramadan geri doner.
    let t = 18_000 + KAL_MS;
    a.adim(t);
    let once = a.adim(t + 300);
    a.bakis = Some(t + 300);
    let sonra = a.adim(t + 300);
    assert!((once - sonra).abs() < 1e-6 && once > 0.1 && once < 0.9);
    assert!(a.adim(t + 340) >= sonra);
}
#[test]
fn izleme_surekli_kapali_ayar_ve_durdurma_gostermez() {
    let mut a = yeni();
    a.izleme = true;
    a.adim(0);
    assert_eq!(a.adim(3 * 3600 * 1000), 1.0);
    a.acik = false;
    let t = 3 * 3600 * 1000 + 1;
    a.adim(t);
    assert_eq!(a.adim(t + 1000), 0.0);
    assert_eq!(a.bekle(t + 1000, 0.0), None, "ayar kapaliyken zamanlayici yok");
    a.bakis = Some(t + 1000);
    assert_eq!((a.adim(t + 1100), a.bekle(t + 1100, 0.0)), (0.0, None));
}
#[test]
fn yakalama_icin_saklanir_izlemede_geri_gelir() {
    let mut a = yeni();
    a.izleme = true;
    a.adim(0);
    assert_eq!(a.adim(1000), 1.0);
    a.saklan = 1000 + SAKLAN_MS;
    a.sil(1000);
    assert_eq!(a.adim(1001), 0.0);
    assert_eq!(a.bekle(1001, 0.0), Some(SAKIN_MS), "geri gelmek icin yoklar");
    a.adim(1000 + SAKLAN_MS);
    assert!(a.adim(1000 + SAKLAN_MS + 400) == 1.0);
}
#[test]
fn ekran_disi_arayuzde_pencere_acilmaz() {
    let app = crate::canli::local_app();
    use crate::pencere::Cmd;
    app.handle(Cmd::Izleme(true, None));
    app.handle(Cmd::Bak(EKRAN));
    assert!(app.kenar.borrow().katman.iter().all(|k| !k.shown()));
    assert!(app.izleme.get());
    app.handle(Cmd::Izleme(false, None));
    assert!(!app.izleme.get());
}
#[test]
fn pencereler_tiklama_gecirir_goruntuye_girmez() {
    use windows::Win32::UI::WindowsAndMessaging::*;
    let app = crate::canli::local_app();
    let k = app.kenar.borrow();
    assert!(k.excluded());
    for l in &k.katman {
        let ex = WINDOW_EX_STYLE(unsafe { GetWindowLongW(l.hwnd, GWL_EXSTYLE) } as u32);
        assert!(ex.contains(WS_EX_TRANSPARENT | WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST));
    }
}

/// Goz denetimi: ARAYUZ_RESIM=klasor, `--ignored`. Ekran yakalanmaz; yapay zeminlere bindirilir.
#[test]
#[ignore = "goz denetimi icin"]
fn kenar_resimleri() {
    let Some(dir) = std::env::var_os("ARAYUZ_RESIM").map(std::path::PathBuf::from) else { return };
    let g = Gfx::new().unwrap();
    for (ad, o) in [("1080", HD), ("4k", Olcu { w: 3840, h: 2160, dpi: 192 })] {
        for (zemin, bg, kutu, yazi) in [("koyu", 0x15171C, 0x23262E, 0xD5D9E2), ("acik", 0xF7F8FA, 0xFFFFFF, 0x202329), ("renkli", 0x2E7D5B, 0xE9B44C, 0xFFFFFF)] {
            let mut d = Dib::new(o.w, o.h).unwrap();
            let k = o.dpi as i32 / 96;
            g.paint(d.dc, o.w, o.h, |p| {
                p.fill(Rect { x: 0, y: 0, w: o.w, h: o.h }, 0.0, bg, 1.0);
                for i in 0..12 {
                    p.fill(Rect { x: 170 * k * i, y: 120 * k, w: 90 * k, h: 1200 * k }, 0.0, kutu, 1.0);
                }
                for i in 0..46 {
                    let t = g.text(&"Dosya  Düzen  Görünüm  Ekle  Biçim  Araçlar  Yardım  ".repeat(8), font(13.0), o.dpi, 1.0e5, false).unwrap();
                    p.text(&t, (4 * k) as f32, ((4 + 24 * i) * k) as f32, yazi);
                }
            })
            .unwrap();
            let hedef = d.pixels_mut();
            for r in o.seritler() {
                let s = Serit::new(&o, r);
                let mut kare = s.taban.clone();
                s.yaz(&o, 0.08, &mut kare);
                for (i, p) in kare.chunks(4).enumerate() {
                    let (x, y) = (r.x + i as i32 % r.w, r.y + i as i32 / r.w);
                    let j = ((y * o.w + x) * 4) as usize;
                    for c in 0..3 {
                        hedef[j + c] = (u32::from(p[c]) + u32::from(hedef[j + c]) * (255 - u32::from(p[3])) / 255).min(255) as u8;
                    }
                }
            }
            let mut out = format!("P6\n{} {}\n255\n", o.w, o.h).into_bytes();
            d.pixels().chunks(4).for_each(|p| out.extend([p[2], p[1], p[0]]));
            std::fs::write(dir.join(format!("kenar_{ad}_{zemin}.ppm")), out).unwrap();
        }
    }
}

/// Bir karenin ve ilk kurulumun suresi; pencere acmaz.
#[test]
#[ignore = "olcum"]
fn kare_suresi() {
    for o in [HD, Olcu { w: 2560, h: 1440, dpi: 120 }, Olcu { w: 3840, h: 2160, dpi: 192 }] {
        let t = Instant::now();
        let s = seritle(&o);
        let kur = t.elapsed();
        let mut d: Vec<_> = s.iter().map(|s| s.taban.clone()).collect();
        let t = Instant::now();
        for i in 0..50 {
            s.iter().zip(&mut d).for_each(|(s, d)| s.yaz(&o, i as f32 / 50.0, d));
        }
        println!("{o:?}: kurulum {kur:?}, kare {:?}, bellek {} KB", t.elapsed() / 50, s.iter().map(|s| s.taban.len() * 2 + s.guc.len()).sum::<usize>() / 1024);
    }
}

/// Gercek pencereler ~4 sn ekranda; girdi yok, ekran yakalanmaz. Arayuz parcaciginin islemci suresini olcer.
#[test]
#[ignore = "ekranda gosterir"]
fn ekranda_gorunur_ve_olculur() {
    use crate::{Ui, UiConfig, UiParts};
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::UI::WindowsAndMessaging::*;
    use windows::Win32::Foundation::POINT;
    // Bu surecin gorunen katman pencereleri.
    let gorunen = || unsafe {
        let (mut h, mut n) = (HWND::default(), 0);
        while let Ok(s) = FindWindowExW(None, h, windows::core::w!("Ajan.Arayuz.Katman"), None) {
            h = s;
            n += usize::from(benim(h) && IsWindowVisible(h).as_bool());
        }
        n
    };
    fn benim(h: HWND) -> bool {
        let mut pid = 0;
        unsafe { windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId(h, Some(&mut pid)) };
        pid == std::process::id()
    }
    let islemci = || unsafe {
        let mut f = [FILETIME::default(); 4];
        let [a, b, c, d] = &mut f;
        GetProcessTimes(GetCurrentProcess(), a, b, c, d).unwrap();
        let ms = |f: FILETIME| ((u64::from(f.dwHighDateTime) << 32) | u64::from(f.dwLowDateTime)) as f64 / 10_000.0;
        ms(f[2]) + ms(f[3])
    };
    let stop = ortak::StopToken::new();
    let parts = UiParts { stop: stop.clone(), physical: Default::default(), on_event: Box::new(|_| {}) };
    let ui = Ui::start_with(parts, UiConfig { hotkey: None, place_file: None, tray: false, ada: true, ..Default::default() }).unwrap();
    let on = unsafe { GetForegroundWindow() };
    let olc = |ad: &str, sn: f64| {
        let (a, t) = (islemci(), Instant::now());
        std::thread::sleep(Duration::from_secs_f64(sn));
        let y = (islemci() - a) / t.elapsed().as_secs_f64() / 10.0;
        println!("{ad}: tek cekirdegin %{y:.2}'si");
    };
    std::thread::sleep(Duration::from_secs(3));
    olc("bosta", 2.0);
    ui.ekrana_bak(EKRAN, true);
    std::thread::sleep(Duration::from_millis(400));
    olc("okuma gorunurken", 1.5);
    assert_eq!(gorunen(), 4);
    for (x, y) in [(5, 500), (900, 20)] {
        assert!(!benim(unsafe { WindowFromPoint(POINT { x, y }) }), "tiklama alttakine gider");
    }
    std::thread::sleep(Duration::from_millis(1600));
    olc("sonduktan sonra", 2.0);
    assert_eq!(gorunen(), 0);
    // Durdurma beklemeden kaldirir, durmusken yeni okuma gostermez.
    ui.set_izleme(true, None);
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(gorunen(), 4);
    stop.stop();
    ui.say("");
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(gorunen(), 0);
    ui.ekrana_bak(EKRAN, true);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(gorunen(), 0);
    println!("odak degisti mi: {}", on != unsafe { GetForegroundWindow() });
    ui.shutdown();
}
