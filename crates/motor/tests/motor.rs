mod ortam;
use motor::*;
use ortak::*;
use ortam::*;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::time::Duration;

fn stale(o: &ActOutcome, i: usize) -> bool {
    matches!(err(o, i), Error::Stale(_))
}
fn blocked(o: &ActOutcome, i: usize) -> bool {
    matches!(err(o, i), Error::Blocked(_))
}
fn typed(s: &str) -> Action {
    Action::Type { text: s.into() }
}
fn press(s: &str) -> Action {
    Action::Key { combo: s.into() }
}

#[test]
fn ogeyle_basar_ve_yeni_ekran_dondurur() {
    let k = kit(Mode::Drive);
    let o = k.go(vec![click(1), click(2)]);
    assert!(o.ok(), "{o:?}");
    assert_eq!(k.fake.sent(), ["oge Kaydet Invoke -", "tik 60,60 Left 1"]);
    let n = o.observation.unwrap();
    assert!(n.id == 2 && n.frame.is_some() && !n.unchanged);
    assert_eq!(k.fake.with(|w| (w.active.clone(), w.released)), (vec![true, false], 0));
}

#[test]
fn durulma_ust_siniri() {
    let k = kit(Mode::Drive);
    k.fake.with(|w| w.animate = true);
    let o = k.go(vec![click(1)]);
    assert!(o.ok() && (350..900).contains(&o.settle_ms), "{}", o.settle_ms);
}

#[test]
fn kullanici_ortada_durdurur() {
    let k = kit(Mode::Drive);
    let s = k.stop.clone();
    k.fake.with(|w| w.on_send = Some(Box::new(move |_| s.stop())));
    let o = k.go(vec![click(1), click(2), click(2)]);
    assert_eq!(o.steps[0].status, StepStatus::Done);
    assert_eq!(err(&o, 1), &Error::Stopped);
    assert_eq!(o.steps[2].status, StepStatus::Skipped);
    assert_eq!(k.fake.sent().len(), 1);
    assert!(o.observation.is_none());
    assert_eq!(k.fake.with(|w| (w.released, *w.active.last().unwrap())), (1, false));
    // Durdurulmusken bakis yok; devam ettirilince eski id gecersiz.
    assert!(matches!(k.engine.observe(&ObserveOptions::default()), Err(Error::Stopped)));
    k.stop.resume_by_user();
    assert!(stale(&k.engine.act(Some(1), vec![click(1)]), 0));
}

#[test]
fn kisa_duraklama_da_partiyi_bitirir() {
    let k = kit(Mode::Drive);
    let s = k.stop.clone();
    k.fake.with(|w| {
        w.on_send = Some(Box::new(move |_| {
            s.pause();
            s.clear_pause();
        }))
    });
    assert_eq!(err(&k.go(vec![click(1), click(2)]), 1), &Error::Paused);
    assert_eq!(k.fake.sent().len(), 1);
}

#[test]
fn bekleme_durdurulur() {
    let k = kit(Mode::Drive);
    let s = k.stop.clone();
    let t = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(60));
        s.stop();
    });
    let o = k.engine.act(None, vec![Action::Wait { ms: 5000 }]);
    t.join().unwrap();
    assert_eq!(err(&o, 0), &Error::Stopped);
    assert!(o.total_ms < 4000, "{}", o.total_ms);
}

#[test]
fn eski_ve_bilinmeyen_id() {
    let k = kit(Mode::Drive);
    let a = k.look().id;
    let b = k.look().id;
    assert!(b > a);
    for id in [Some(a), Some(99), None] {
        let o = k.engine.act(id, vec![Action::Wait { ms: 0 }, typed("x")]);
        assert!(stale(&o, 1) && o.steps[0].status == StepStatus::Skipped);
        assert!(o.observation.is_some(), "yeni ekran ayni cevapta");
    }
    assert!(k.fake.sent().is_empty());
}

#[test]
fn id_istemeyenler() {
    let k = kit(Mode::Drive);
    let o = k.engine.act(
        None,
        vec![
            Action::OpenApp { name: "hesap".into() },
            Action::OpenUrl { url: "https://a.b".into() },
            Action::FocusWindow { hwnd: 2 },
        ],
    );
    assert!(o.ok());
    assert_eq!(k.fake.sent(), ["ac hesap", "adres https://a.b", "one 2"]);
    assert_eq!(o.observation.unwrap().window.unwrap().hwnd, 2);
}

#[test]
fn bakis_ile_eylem_arasinda_degisim() {
    type Change = fn(&mut World);
    let cases: [(Change, Action); 11] = [
        (|w| w.front = Some(2), click(1)),
        (|w| w.front = None, typed("x")),
        (|w| w.win(1).pid += 1, click(1)),
        (|w| w.win(1).start_time += 1, click(1)),
        (|w| w.windows.clear(), click(1)),
        (|w| w.elements.clear(), click(1)),
        (|w| w.elements[0].name = "Sil".into(), click(1)),
        // Pencere kaydi: nokta artik baska ogeyi gosterir, ya da ne gosterdigi hic bilinmiyordu.
        (|w| (w.win(1).rect.x, w.elements[1].rect.x) = (200, 210), point(20, 60)),
        (|w| w.win(1).rect.x += 5, point(500, 500)),
        // Noktadaki oge kaydi.
        (|w| w.elements[1].rect.y += 300, point(20, 60)),
        // Araya baska uygulamanin penceresi girdi (odak almadan).
        (|w| w.windows.reverse(), point(20, 60)),
    ];
    for (i, (change, a)) in cases.into_iter().enumerate() {
        let k = kit(Mode::Drive);
        let id = k.look().id;
        k.fake.with(change);
        let o = k.engine.act(Some(id), vec![a]);
        assert!(stale(&o, 0), "{i}: {o:?}");
        assert!(k.fake.sent().is_empty(), "{i}");
    }
}

#[test]
fn oge_canli_yerinden_tiklanir() {
    let k = kit(Mode::Drive);
    let id = k.look().id;
    k.fake.with(|w| w.elements[1].rect.x = 300);
    assert!(k.engine.act(Some(id), vec![click(2)]).ok());
    assert_eq!(k.fake.sent(), ["tik 350,60 Left 1"]);
}

#[test]
fn devre_disi_oge() {
    let k = kit(Mode::Drive);
    k.fake.with(|w| w.elements[0].enabled = false);
    assert!(matches!(err(&k.go(vec![click(1)]), 0), Error::Unsupported(_)));
    assert!(k.fake.sent().is_empty());
}

#[test]
fn nokta_pencere_disinda() {
    let k = kit(Mode::Drive);
    assert!(stale(&k.go(vec![point(1000, 5)]), 0));
    assert!(stale(&k.go(vec![Action::Drag { from: (20, 60), to: (-1, 5) }]), 0));
    assert!(stale(&k.go(vec![Action::Scroll { dx: 0, dy: 1, at: Some((5000, 5)) }]), 0));
    assert!(k.fake.sent().is_empty());
}

#[test]
fn nokta_altindaki_oge_riske_girer() {
    let k = kit(Mode::Drive);
    k.fake.with(|w| w.elements[1].name = "Sil".into());
    assert!(blocked(&k.go(vec![point(20, 60)]), 0));
    assert!(blocked(&k.go(vec![click(2)]), 0));
    // Suruklemenin birakildigi yer de sayilir.
    assert!(blocked(&k.go(vec![Action::Drag { from: (500, 500), to: (20, 60) }]), 0));
    // Odaktaki parola alani.
    k.fake.with(|w| {
        let mut e = w.elements[2].clone();
        e.password = true;
        w.focused = Some(e);
    });
    assert!(blocked(&k.go(vec![typed("x")]), 0));
    assert!(k.fake.sent().is_empty());
}

fn confirm_kit() -> Kit {
    let k = kit(Mode::Drive);
    k.fake.with(|w| w.elements[0].name = "Onayli".into());
    k
}

#[test]
fn onay_verilir() {
    let k = confirm_kit();
    let s = k.stop.clone();
    // Gercek nobet gibi: fare yalniz `active` iken duraklatir; soru acikken kapali olmali.
    k.fake.with(|w| {
        w.on_confirm = Some(Box::new(move |w| {
            if *w.active.last().unwrap() {
                s.pause();
            }
        }))
    });
    let o = k.go(vec![click(1), click(2)]);
    assert!(o.ok(), "{o:?}");
    assert_eq!(k.fake.with(|w| w.active.clone()), [true, false, true, false]);
    let q = k.fake.with(|w| w.asked.clone());
    assert_eq!(q.len(), 1);
    for part in ["notepad.exe", "\"Not\"", "\"Onayli\" düğmesi", "sol düğmeyle tıklanacak", "kaydetme"] {
        assert!(q[0].detail.contains(part), "{}", q[0].detail);
    }
}

#[test]
fn onay_reddi() {
    let k = confirm_kit();
    k.fake.with(|w| w.approve = false);
    let o = k.go(vec![click(1), click(2)]);
    assert_eq!(err(&o, 0), &Error::Denied);
    assert_eq!(o.steps[1].status, StepStatus::Skipped);
    assert!(k.fake.sent().is_empty() && o.observation.is_none());
    // Hicbir sey degismedi: id gecerli kalir.
    assert!(k.engine.act(Some(1), vec![click(2)]).ok());
}

#[test]
fn onay_acikken_ekran_degisir() {
    type Change = fn(&mut World);
    let cases: [Change; 7] = [
        |w| w.front = Some(2),
        |w| w.win(1).title = "Baska sekme".into(),
        |w| w.win(1).pid += 1,
        |w| w.win(1).elevated = true,
        |w| w.elements.clear(),
        |w| w.elements[0].name = "Sil".into(),
        |w| w.elements[0].acts.clear(),
    ];
    for (i, c) in cases.into_iter().enumerate() {
        let k = confirm_kit();
        k.fake.with(|w| w.on_confirm = Some(Box::new(c)));
        let o = k.go(vec![click(1)]);
        assert!(stale(&o, 0) || blocked(&o, 0), "{i}: {o:?}");
        assert!(k.fake.sent().is_empty(), "{i}");
        assert_eq!(k.fake.with(|w| w.asked.len()), 1, "{i}");
    }
}

#[test]
fn bilinmeyen_noktada_pikseller_degisirse_onay_duser() {
    let k = kit(Mode::Drive);
    k.fake.with(|w| w.on_confirm = Some(Box::new(|w| w.hash += 1)));
    assert!(stale(&k.go(vec![point(500, 500)]), 0));
    assert!(k.fake.sent().is_empty());
    assert!(k.go(vec![point(500, 500)]).ok());
}

#[test]
fn onay_acikken_durdurma_ve_iptal() {
    let k = confirm_kit();
    let s = k.stop.clone();
    k.fake.with(|w| {
        w.confirm_blocks = true;
        w.on_confirm = Some(Box::new(move |_| s.stop()));
    });
    let o = k.go(vec![click(1)]);
    assert!(err(&o, 0) == &Error::Stopped && o.total_ms < 2000);
    assert!(k.fake.sent().is_empty());

    let k = confirm_kit();
    let id = k.look().id;
    let opts = ActOptions::default();
    let c = opts.cancel.clone();
    k.fake.with(|w| {
        w.confirm_blocks = true;
        w.on_confirm = Some(Box::new(move |_| c.cancel()));
    });
    let o = k.engine.act_with(Some(id), vec![click(1)], &opts);
    assert!(blocked(&o, 0) && o.total_ms < 2000);
    assert!(k.fake.sent().is_empty());
}

#[test]
fn invoke_belirsizse_tekrar_tiklanmaz() {
    for e in [Error::Timeout, Error::Os("x".into()), Error::Stale("x".into())] {
        let k = kit(Mode::Drive);
        k.fake.with(|w| w.act_error = Some(e.clone()));
        let o = k.go(vec![click(1), click(2)]);
        assert_eq!(err(&o, 0), &e);
        assert_eq!(k.fake.sent(), ["denendi Invoke"]);
        assert_eq!(o.steps[0].message.contains("belirsiz"), !matches!(e, Error::Stale(_)));
    }
    // Desteklenmiyor = hic yapilmadi: fareyle surer.
    let k = kit(Mode::Drive);
    k.fake.with(|w| w.act_error = Some(Error::Unsupported("x".into())));
    assert!(k.go(vec![click(1)]).ok());
    assert_eq!(k.fake.sent(), ["denendi Invoke", "tik 60,20 Left 1"]);
}

#[test]
fn fareye_donus_ayni_soruyu_yinelemez() {
    let k = confirm_kit();
    k.fake.with(|w| w.act_error = Some(Error::Unsupported("x".into())));
    assert!(k.go(vec![click(1)]).ok());
    assert_eq!(k.fake.sent(), ["denendi Invoke", "tik 60,20 Left 1"]);
    assert_eq!(k.fake.with(|w| w.asked.len()), 1);
    // Izin o tiklamaya aitti: yeni istek yine sorulur.
    assert!(k.go(vec![click(1)]).ok());
    assert_eq!(k.fake.with(|w| w.asked.len()), 2);
}

#[test]
fn hayir_denen_soru_ayni_gorevde_yinelenmez() {
    let k = confirm_kit();
    k.fake.with(|w| w.approve = false);
    // Gorevi bildirmeyen dis istemcide her istek sorulur.
    for n in 1..=2 {
        assert_eq!(err(&k.go(vec![click(1)]), 0), &Error::Denied);
        assert_eq!(k.fake.with(|w| w.asked.len()), n);
    }
    k.fake.with(|w| w.asked.clear());
    k.engine.yeni_gorev(Tekrar::default());
    for _ in 0..2 {
        assert_eq!(err(&k.go(vec![click(1)]), 0), &Error::Denied);
    }
    assert_eq!(k.fake.with(|w| w.asked.len()), 1);
    // Kullanici ayni seyi yeniden isterse sorulur; modelsiz is gorev numarasini artirmaz.
    k.engine.yeni_istek();
    assert_eq!(err(&k.go(vec![click(1)]), 0), &Error::Denied);
    assert_eq!(k.fake.with(|w| w.asked.len()), 2);
    k.fake.with(|w| w.asked.truncate(1));
    // Baska is sorulur; yeni gorevde ayni is de yeniden sorulur.
    assert_eq!(err(&k.go(vec![Action::Key { combo: "alt+f4".into() }]), 0), &Error::Denied);
    assert_eq!(k.fake.with(|w| w.asked.len()), 2);
    k.engine.yeni_gorev(Tekrar::default());
    k.fake.with(|w| w.approve = true);
    assert!(k.go(vec![click(1)]).ok());
    assert_eq!(k.fake.with(|w| w.asked.len()), 3);
}

#[test]
fn yonetici_penceresi() {
    for mode in [Mode::Drive, Mode::Guide, Mode::DryRun] {
        let k = kit(mode);
        k.fake.with(|w| w.win(1).elevated = true);
        let o = k.go(vec![click(1)]);
        assert!(blocked(&o, 0) && o.steps[0].message.contains("yonetici"));
        k.fake.with(|w| w.win(2).elevated = true);
        assert!(blocked(&k.go(vec![Action::FocusWindow { hwnd: 2 }]), 0));
        assert!(k.fake.sent().is_empty());
    }
}

#[test]
fn deneme_ve_rehber_hicbir_sey_gondermez() {
    for mode in [Mode::DryRun, Mode::Guide] {
        let k = kit(mode);
        k.fake.with(|w| w.elements[0].name = "Onayli".into());
        let o = k.go(vec![
            click(1),
            click(2),
            point(20, 60),
            Action::SetText { no: 4, text: "a".into() },
            typed("b"),
            press("enter"),
            Action::Scroll { dx: 0, dy: 1, at: None },
            Action::Drag { from: (20, 60), to: (30, 60) },
            Action::OpenApp { name: "x".into() },
            Action::OpenUrl { url: "https://x.y".into() },
            Action::FocusWindow { hwnd: 2 },
        ]);
        assert!(o.steps.iter().all(|s| s.status == StepStatus::Planned), "{o:?}");
        assert!(o.steps[0].message.contains("onay gerekir"));
        let n = k.fake.with(|w| (w.sent.len(), w.asked.len(), w.released, w.active.len()));
        assert_eq!(n, (0, 0, 0, 0));
        assert!(o.observation.is_none());
        // Engellenecek sey denemede de engelli gorunur.
        k.fake.with(|w| w.elements[0].name = "Sil".into());
        assert!(blocked(&k.go(vec![click(1)]), 0));
    }
}

fn only(mode: Mode) -> Kit {
    kit_cfg(Config { only_app: Some("Notepad".into()), ..config(mode) })
}

#[test]
fn tek_uygulama_sizdirmaz() {
    let k = only(Mode::Drive);
    k.fake.with(|w| w.front = Some(2));
    assert_eq!(k.look().window.unwrap().hwnd, 1);
    assert!(k.engine.windows().unwrap().iter().all(|w| w.hwnd == 1));
    let opt = ObserveOptions { window: Some(2), ..Default::default() };
    let e = k.engine.observe(&opt).unwrap_err().to_string();
    assert!(!e.contains("gizli") && !e.contains("Banka"));
    for a in [
        Action::FocusWindow { hwnd: 2 },
        Action::OpenApp { name: "gizli".into() },
        Action::OpenUrl { url: "https://x.y".into() },
        click(1), // pencere onde degil
    ] {
        assert!(!k.go(vec![a]).ok());
    }
    k.fake.with(|w| w.front = Some(1));
    for c in ["win+r", "alt+tab", "Ctrl + Esc"] {
        assert!(blocked(&k.go(vec![press(c)]), 0));
    }
    assert!(k.fake.sent().is_empty());
    assert!(k.go(vec![Action::OpenApp { name: "notepad.exe".into() }]).ok());
    // Uygulama kapaninca monitore dusulmez.
    let n = k.look().id;
    k.fake.with(|w| w.windows.remove(0));
    assert!(k.engine.act(Some(n), vec![click(1)]).observation.is_none());
    assert!(k.engine.act(None, vec![Action::Wait { ms: 0 }]).observation.is_none());
    assert!(matches!(k.engine.observe(&ObserveOptions::default()), Err(Error::NotFound(_))));
    k.fake.with(|w| {
        assert!(w.captured.iter().all(|t| matches!(t, Target::Window(x) if x.hwnd == 1)));
        assert!(w.listed.iter().all(|h| *h == 1));
    });
}

#[test]
fn kendi_penceremiz_hedef_olamaz() {
    let k = kit(Mode::Drive);
    k.fake.with(|w| w.win(1).pid = std::process::id());
    assert_eq!(k.look().window.unwrap().hwnd, 2);
    assert!(!k.go(vec![Action::FocusWindow { hwnd: 1 }]).ok());
    assert!(k.fake.sent().is_empty());
}

#[test]
fn arka_plan_yalniz_oge_eylemi() {
    let k = only(Mode::Background);
    k.fake.with(|w| w.front = Some(2));
    assert!(k.go(vec![click(1), Action::SetText { no: 3, text: "Ali".into() }]).ok());
    assert_eq!(k.fake.sent(), ["oge Kaydet Invoke -", "oge Ad SetValue Ali"]);
    for a in [
        click(2),
        point(20, 60),
        Action::ClickElement { no: 1, button: Button::Right, count: 1 },
        Action::SetText { no: 4, text: "x".into() },
        typed("x"),
        press("enter"),
        Action::Scroll { dx: 0, dy: 1, at: None },
        Action::Drag { from: (20, 60), to: (30, 60) },
        Action::FocusWindow { hwnd: 1 },
        Action::OpenApp { name: "notepad".into() },
    ] {
        assert!(matches!(err(&k.go(vec![a]), 0), Error::Unsupported(_)));
    }
    assert_eq!(k.fake.sent().len(), 2);
    k.fake.with(|w| w.act_error = Some(Error::Unsupported("x".into())));
    assert!(!k.go(vec![click(1)]).ok());
    assert_eq!(k.fake.sent().last().unwrap(), "denendi Invoke");
    // Secili uygulama yoksa arka plan calismaz.
    assert!(blocked(&kit(Mode::Background).go(vec![click(1)]), 0));
}

#[test]
fn alan_yazma_ve_uzun_metin() {
    let k = kit(Mode::Drive);
    assert!(k.go(vec![Action::SetText { no: 4, text: "yeni".into() }]).ok());
    assert_eq!(k.fake.sent(), ["oge Eski Focus -", "tus ctrl+a", "yaz yeni"]);

    // Uzun metin yazilirken pencere degisirse kalani gitmez.
    let k = kit(Mode::Drive);
    k.fake.with(|w| w.on_send = Some(Box::new(|w| w.front = Some(2))));
    let o = k.go(vec![typed(&"ş".repeat(600))]);
    assert!(stale(&o, 0) && o.steps[0].message.contains("500/600"));
    assert_eq!(k.fake.sent().len(), 1);
}

#[test]
fn olcekli_ve_eksi_kokenli_koordinat() {
    let k = kit(Mode::Drive);
    k.fake.with(|w| {
        w.win(1).rect = Rect { x: -1920, y: -200, w: 1920, h: 1080 };
        w.size = (960, 540);
        w.elements[1].rect = Rect { x: -1900, y: -190, w: 50, h: 50 };
    });
    let o = k.look();
    let at = |x, y| k.engine.image_to_screen(o.id, x, y);
    assert_eq!(at(0, 0), Ok((-1919, -199)));
    assert_eq!(at(959, 539), Ok((-1, 879)));
    assert!(at(960, 0).is_err() && at(-1, 0).is_err() && at(i64::MAX, 0).is_err());
    assert!(k.engine.image_to_screen(o.id + 1, 0, 0).is_err());
    let v = o.view.unwrap();
    assert_eq!(v.to_image(o.elements[1].rect), Rect { x: 10, y: 5, w: 25, h: 25 });
    let (x, y) = at(20, 20).unwrap();
    assert!(k.engine.act(Some(o.id), vec![point(x, y)]).ok());
    assert_eq!(k.fake.sent(), [format!("tik {x},{y} Left 1")]);
}

#[test]
fn degismeyen_goruntu_gonderilmez() {
    let k = kit(Mode::Drive);
    let see = |previous_id, image, max_edge| {
        k.engine.observe(&ObserveOptions { previous_id, image, window: None, max_edge }).unwrap()
    };
    let a = see(None, true, None);
    let b = see(Some(a.id), true, None);
    assert!(b.unchanged && b.frame.is_none() && b.view.is_some());
    // Boyut farkliysa ya da model goruntuyu hic almadiysa "degismedi" denmez.
    let c = see(Some(b.id), true, Some(500));
    assert!(!c.unchanged && c.frame.is_some());
    let d = see(None, false, None);
    assert!(d.frame.is_none() && see(Some(d.id), true, None).frame.is_some());
    k.fake.with(|w| w.hash += 1);
    assert!(see(Some(b.id), true, None).frame.is_some());
}

#[test]
fn panikte_birakir() {
    let k = kit(Mode::Drive);
    let id = k.look().id;
    k.fake.with(|w| w.panic_on_send = true);
    assert!(catch_unwind(AssertUnwindSafe(|| k.engine.act(Some(id), vec![click(2)]))).is_err());
    assert_eq!(k.fake.with(|w| (w.active.clone(), w.released)), (vec![true, false], 1));
    k.fake.with(|w| w.panic_on_send = false);
    assert!(!k.engine.status().busy);
    // Panikte gonderilen bilinmez: eski id ile devam edilemez.
    assert!(stale(&k.engine.act(Some(id), vec![click(2)]), 0));
    assert!(k.go(vec![click(2)]).ok());
}

#[test]
fn sinirlar() {
    let k = kit(Mode::Drive);
    for a in [
        Action::ClickElement { no: 1, button: Button::Left, count: 0 },
        typed(&"a".repeat(MAX_TEXT + 1)),
        press("\n"),
        Action::Scroll { dx: 0, dy: i32::MIN, at: None },
        Action::OpenUrl { url: "file:///c:/x".into() },
        Action::OpenUrl { url: "javascript:1".into() },
        Action::Wait { ms: MAX_WAIT_MS + 1 },
    ] {
        // Gecersiz son adim, ilk adimi da durdurur.
        assert!(matches!(err(&k.go(vec![click(1), a]), 1), Error::Unsupported(_)));
    }
    assert!(!k.go(vec![Action::Wait { ms: 0 }; MAX_ACTIONS + 1]).ok());
    assert!(k.go(vec![]).steps.is_empty());
    assert!(k.fake.sent().is_empty());
}

#[test]
fn gunluk_icerik_yazmaz() {
    let p = std::env::temp_dir().join(format!("motor-test-{}.jsonl", std::process::id()));
    let _ = std::fs::remove_file(&p);
    let k = kit_cfg(Config { log_path: Some(p.clone()), ..config(Mode::Drive) });
    k.go(vec![Action::SetText { no: 3, text: "cokgizli".into() }, typed("dahagizli")]);
    let log = std::fs::read_to_string(&p).unwrap();
    let _ = std::fs::remove_file(&p);
    assert!(log.lines().count() >= 4 && log.contains("\"tur\":\"yaz\""), "{log}");
    for s in ["gizli", "\"Ad", "Not\"", "notepad", "jpeg"] {
        assert!(!log.contains(s), "{s}: {log}");
    }
    assert!(log.lines().all(|l| serde_json::from_str::<serde_json::Value>(l).is_ok()));
}

// ---- bagimsiz inceleme bulgulari ----

#[test]
fn onaydan_sonraki_duraklama_kazanir() {
    // active yeniden true olur olmaz kullanici dokunur; duraklama hemen kalksa da onay duser.
    for clear in [true, false] {
        let k = confirm_kit();
        let s = k.stop.clone();
        k.fake.with(|w| w.elements[0].name = "Onayli".into());
        k.fake.with(|w| {
            w.on_active = Some(Box::new(move |w| {
                if w.active == [true, false, true] {
                    s.pause();
                    if clear {
                        s.clear_pause();
                    }
                }
            }))
        });
        let o = k.go(vec![click(1)]);
        assert_eq!(err(&o, 0), &Error::Paused);
        assert!(k.fake.sent().is_empty() && o.total_ms < 500);
    }
}

#[test]
fn onayda_taninmayan_hedef_pikselle_dogrulanir() {
    let doc = || element(9, "document", "Sayfa", 300, &[]);
    for focused in [None, Some(doc())] {
        let k = kit(Mode::Drive);
        k.fake.with(|w| {
            w.focused = focused.clone();
            w.on_confirm = Some(Box::new(|w| w.hash += 1));
        });
        assert!(stale(&k.go(vec![typed("x")]), 0));
        assert!(k.fake.sent().is_empty());
        // Yanip sonen imlec: goruntu kisa surede eski haline donerse onay gecerli.
        let f = k.fake.clone();
        k.fake.with(|w| {
            w.on_confirm = Some(Box::new(move |w| {
                w.hash += 1;
                let f = f.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(150));
                    f.with(|w| w.hash -= 1);
                });
            }))
        });
        assert!(k.go(vec![typed("x")]).ok());
    }
    // Adli bir kap (belge) icindeki nokta da taninmaz sayilir.
    let k = kit(Mode::Drive);
    k.fake.with(|w| {
        let mut e = element(9, "document", "Onayli", 300, &[]);
        e.rect.h = 400;
        w.elements.push(e);
        w.on_confirm = Some(Box::new(|w| w.hash += 1));
    });
    assert!(stale(&k.go(vec![point(50, 400)]), 0));
    assert!(k.fake.sent().is_empty());
}

/// Listede gorunmeyen, ayni surecten ust pencere: gorev cubugu ya da menu.
fn cover(w: &mut World, title: &str, name: &str) {
    let mut t = window(50, "notepad.exe", title);
    t.pid = w.win(1).pid;
    let mut e = element(1, "menuitem", name, 50, &[]);
    (e.hwnd, e.runtime_id) = (50, vec![50]);
    w.over = Some((t, e));
}

#[test]
fn ayni_surecin_baska_penceresine_tiklanmaz() {
    let all = || {
        [
            point(20, 60),
            click(2),
            Action::Drag { from: (20, 60), to: (30, 60) },
            Action::Scroll { dx: 0, dy: 1, at: None },
        ]
    };
    for a in all() {
        let k = kit(Mode::Drive);
        k.fake.with(|w| cover(w, "", "Baslat"));
        assert!(stale(&k.go(vec![a]), 0));
        assert!(k.fake.sent().is_empty());
    }
    // Ne oldugu hic bilinmiyorsa da.
    for a in all() {
        let k = kit(Mode::Drive);
        k.fake.with(|w| w.no_hit = true);
        assert!(stale(&k.go(vec![a]), 0));
        assert!(k.fake.sent().is_empty());
    }
}

#[test]
fn kendi_menusu_kullanilir_ve_riski_olculur() {
    let run = |title: &str, name: &str, edit: fn(&mut WindowInfo)| {
        let k = kit(Mode::Drive);
        k.fake.with(|w| {
            cover(w, title, name);
            edit(&mut w.over.as_mut().unwrap().0);
            w.owned = Some(50);
        });
        (k.go(vec![point(20, 60)]), k)
    };
    let (o, k) = run("", "Yazdir", |_| {});
    assert!(o.ok() && k.fake.sent().len() == 1, "{o:?}");
    let (o, k) = run("Alt", "Onayli", |_| {});
    assert!(o.ok() && k.fake.with(|w| w.asked[0].detail.contains("\"Alt\"")));
    assert!(blocked(&run("", "Sil", |_| {}).0, 0));
    assert!(blocked(&run("Tehlikeli", "Yazdir", |_| {}).0, 0));
    assert!(blocked(&run("", "Yazdir", |t| t.elevated = true).0, 0));
    assert!(stale(&run("", "Yazdir", |t| t.pid += 1).0, 0));
}

#[test]
fn odak_baska_penceredeyse_yazilmaz() {
    let k = kit(Mode::Drive);
    k.fake.with(|w| w.focused.as_mut().unwrap().hwnd = 50);
    for a in [typed("x"), press("enter")] {
        assert!(stale(&k.go(vec![a]), 0));
    }
    assert!(k.fake.sent().is_empty());
}

/// Model dusunurken kullanici ayni pencerede baska alana gecerse metin oraya gitmez.
#[test]
fn bakistan_sonra_odak_baska_alana_gectiyse_yazilmaz() {
    for (gecti, adim) in [(true, vec![typed("x")]), (false, vec![typed("x")]), (true, vec![click(3), typed("x")])] {
        let k = kit(Mode::Drive);
        k.fake.with(|w| w.elements[2].focused = true);
        let id = k.look().id;
        if gecti {
            k.fake.with(|w| w.focused = Some(w.elements[3].clone()));
        }
        // Once kendi alanina tiklayan parti odagi kendisi belirler.
        let olur = !gecti || adim.len() == 2;
        let o = k.engine.act(Some(id), adim);
        assert_eq!(o.ok(), olur, "{o:?}");
        assert_eq!(k.fake.sent().iter().any(|s| s == "yaz x"), olur);
    }
}

#[test]
fn alan_olmayana_ve_kimliksize_yazilmaz() {
    let set = |no| Action::SetText { no, text: " ".into() };
    let k = kit(Mode::Drive);
    assert!(matches!(err(&k.go(vec![set(2)]), 0), Error::Unsupported(_)));
    assert!(k.fake.sent().is_empty());
    // Kimligi bos alan, kimligi bos baska odakla karistirilmaz.
    k.fake.with(|w| w.elements[3].runtime_id.clear());
    assert!(stale(&k.go(vec![set(4)]), 0));
    assert_eq!(k.fake.sent(), ["oge Eski Focus -"]);
}

#[test]
fn duraklayinca_bakilmaz() {
    let k = kit(Mode::Drive);
    let s = k.stop.clone();
    k.fake.with(|w| w.on_send = Some(Box::new(move |_| s.pause())));
    let id = k.look().id;
    let n = k.fake.with(|w| w.captured.len());
    let o = k.engine.act(Some(id), vec![click(1), click(2)]);
    assert!(err(&o, 1) == &Error::Paused && o.observation.is_none() && o.settle_ms == 0);
    assert_eq!(k.fake.with(|w| w.captured.len()), n);
    assert!(k.engine.status().latest_id.is_none());
}

#[test]
fn partide_sonraki_koordinat() {
    let drag = |a, b| Action::Drag { from: a, to: b };
    // Taninan oge yerindeyse surer.
    let k = kit(Mode::Drive);
    assert!(k.go(vec![click(1), point(20, 60), drag((20, 60), (20, 20))]).ok());
    // Taninmayan nokta: ilk adimken serbest, girdi gittikten sonra degil.
    assert!(k.go(vec![point(500, 500)]).ok());
    let n = k.fake.sent().len();
    for a in [point(500, 500), drag((20, 60), (500, 500))] {
        assert!(stale(&k.go(vec![click(1), a]), 1));
    }
    assert_eq!(k.fake.sent().len(), n + 2);
    // Ilk adim noktanin ustune pencere ici bir kutu acti.
    let k = kit(Mode::Drive);
    k.fake.with(|w| {
        w.on_send = Some(Box::new(|w| {
            let mut e = element(8, "button", "Tamam", 0, &[]);
            e.rect = Rect { x: 0, y: 30, w: 500, h: 60 };
            w.elements.insert(0, e);
        }))
    });
    assert!(stale(&k.go(vec![click(1), point(20, 60)]), 1));
    assert_eq!(k.fake.sent().len(), 1);
    // Surukleme uclari da bakistan beri yerinde olmali.
    let k = kit(Mode::Drive);
    let id = k.look().id;
    k.fake.with(|w| w.elements[1].rect.y += 300);
    assert!(stale(&k.engine.act(Some(id), vec![drag((20, 60), (500, 500))]), 0));
}

#[test]
fn metindeki_enter_tab_ve_odak() {
    let k = kit(Mode::Drive);
    k.fake.with(|w| {
        w.focused.as_mut().unwrap().name = "Sohbet".into();
        w.approve = false;
    });
    for t in ["selam\n", "selam\r", "a\r\nb"] {
        assert_eq!(err(&k.go(vec![typed(t)]), 0), &Error::Denied);
    }
    k.fake.with(|w| {
        let mut e = element(6, "field", "Sohbet", 160, &[ElementAct::Focus]);
        e.hwnd = 1;
        w.elements.push(e);
    });
    assert_eq!(err(&k.go(vec![Action::SetText { no: 6, text: "a\nb".into() }]), 0), &Error::Denied);
    assert!(k.fake.sent().is_empty());
    assert!(k.go(vec![typed("selam")]).ok());

    // Sekme odagi baska alana tasidi: kalani oraya yazilmaz.
    let k = kit(Mode::Drive);
    k.fake.with(|w| {
        w.on_send = Some(Box::new(|w| {
            if w.sent.last().unwrap().ends_with('\t') {
                w.focused = Some(w.elements[3].clone());
            }
        }))
    });
    let o = k.go(vec![typed("ali\tgizli")]);
    assert!(stale(&o, 0) && o.steps[0].message.contains("4/9"), "{o:?}");
    assert_eq!(k.fake.sent(), ["yaz ali\t"]);
    // Odak tasinmiyorsa (duzenleyici) metin tamamlanir.
    let k = kit(Mode::Drive);
    assert!(k.go(vec![typed("a\tb\nc")]).ok());
    assert_eq!(k.fake.sent(), ["yaz a\t", "yaz b\n", "yaz c"]);
    // Baska denetim karakteri, alan silinmeden reddedilir.
    for a in [typed("a\u{1b}"), Action::SetText { no: 4, text: "\u{8}".into() }] {
        assert!(matches!(err(&k.go(vec![a]), 0), Error::Unsupported(_)));
    }
    assert_eq!(k.fake.sent().len(), 3);
}

#[test]
fn onayda_metnin_tamami_gorunur() {
    let k = kit(Mode::Drive);
    k.fake.with(|w| w.focused = None);
    let text = format!("{}\nGIZLI\u{202e}{}", "a".repeat(5000), "b".repeat(4000));
    assert!(k.go(vec![typed(&text)]).ok());
    let d = k.fake.with(|w| w.asked[0].detail.clone());
    assert!(d.contains(&format!("{}\\nGIZLI\\u{{202e}}{}\"", "a".repeat(5000), "b".repeat(4000))));
    assert_eq!(d.lines().count(), 2);
}

#[test]
fn satira_tek_tik_acmaz_yalniz_secer() {
    let k = kit(Mode::Drive);
    k.fake.with(|w| {
        w.elements[0].role = "row".into();
        w.elements[0].acts = vec![ElementAct::Invoke, ElementAct::Select];
    });
    let o = k.go(vec![click(1)]);
    assert!(o.ok(), "{o:?}");
    assert_eq!(k.fake.sent(), ["oge Kaydet Select -"]);
}

#[test]
fn kip_calisirken_degisir_ve_suren_isi_keser() {
    let mut k = kit(Mode::DryRun);
    let o = k.go(vec![click(1)]);
    assert_eq!(o.steps[0].status, StepStatus::Planned);
    k.engine.set_mode(Mode::Drive);
    assert_eq!((k.engine.mode(), k.stop.state()), (Mode::Drive, GuardState::Ready));
    assert!(k.go(vec![click(1)]).ok());
    let n = k.fake.sent().len();

    let e = &k.engine;
    std::thread::scope(|s| {
        let is = s.spawn(|| e.act(None, vec![Action::Wait { ms: 5000 }, Action::OpenApp { name: "notepad".into() }]));
        std::thread::sleep(Duration::from_millis(150));
        e.set_mode(Mode::DryRun);
        let o = is.join().unwrap();
        assert_eq!(err(&o, 0), &Error::Paused);
        assert!(o.total_ms < 2000);
    });
    assert_eq!((k.engine.mode(), k.fake.sent().len()), (Mode::DryRun, n));
    let _ = &mut k;
}

/// Onay acikken kip degisimi cevabi beklemez; sonradan verilen izin de gecmez.
#[test]
fn kip_degisimi_bekleyen_onayi_kapatir() {
    let k = kit(Mode::Drive);
    k.fake.with(|w| (w.confirm_blocks, w.approve) = (true, true));
    let e = &k.engine;
    let bas = std::time::Instant::now();
    let asked = |n: usize| {
        while k.fake.with(|w| w.asked.len()) < n {
            assert!(bas.elapsed().as_secs() < 4, "onay sorulmadi");
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    std::thread::scope(|s| {
        let is = s.spawn(|| k.go(vec![press("alt+f4")]));
        asked(1);
        e.set_mode(Mode::Background);
        assert_eq!(err(&is.join().unwrap(), 0), &Error::Paused);
        // Terminal onayi motorun is kilidini tutmaz.
        let is = s.spawn(|| e.confirm_shell("t", "d", true, &Cancel::default()));
        asked(2);
        e.set_mode(Mode::DryRun);
        assert_eq!(is.join().unwrap(), Err(Error::Paused));
    });
    assert!(bas.elapsed().as_secs() < 3, "{:?}", bas.elapsed());
    assert_eq!((e.mode(), k.stop.state()), (Mode::DryRun, GuardState::Ready));
    assert!(k.fake.sent().is_empty());
}

#[test]
fn durdurulmusken_kip_degisimi_devam_ettirmez() {
    let k = kit(Mode::DryRun);
    k.stop.stop();
    k.engine.set_mode(Mode::Drive);
    assert_eq!(k.stop.state(), GuardState::Stopped);
}

// ---- akilli bekleme ----

/// Bakmadan bekler: ilk yakalama beklemenin kendisindendir.
fn wait(k: &Kit, ms: u32) -> ActOutcome {
    k.engine.act(None, vec![Action::Wait { ms }])
}

/// Ilk yakalamadan bu yana gecen sureye (ms) gore ekran.
fn screen_by_time(k: &Kit, f: impl Fn(u128) -> u64 + Send + 'static) {
    let mut start = None;
    k.fake.with(|w| {
        w.on_capture = Some(Box::new(move |w| {
            let t = *start.get_or_insert_with(std::time::Instant::now);
            w.hash = f(t.elapsed().as_millis());
        }))
    });
}

fn early(o: &ActOutcome) -> bool {
    assert!(o.ok() && o.observation.is_some(), "{o:?}");
    let s = &o.steps[0];
    assert!(s.message == "tamam" || s.message.contains("gerekirse yeniden bekle") || s.message.starts_with("ekran duruldu, "), "{s:?}");
    s.message.starts_with("ekran duruldu, ")
}

#[test]
fn bekleme_ekran_degisip_durulunca_biter() {
    // Deneme kipinde de ayni; ekrandan baska hicbir seye dokunulmaz.
    for mode in [Mode::Drive, Mode::DryRun] {
        let k = kit(mode);
        // 1000 ms'ye dek yukleniyor, sonra sabit.
        screen_by_time(&k, |t| 1 + (t.min(1000) / 100) as u64);
        let o = wait(&k, 6000);
        assert!(early(&o), "{o:?}");
        assert!((1650..3500).contains(&o.steps[0].ms), "{o:?}");
        assert!(k.fake.sent().is_empty());
    }
}

#[test]
fn bekleme_en_erken_alt_sinirda_biter() {
    let k = kit(Mode::Drive);
    // Hemen degisen ekran: ara durum olabilir, 1500 ms'den once bitmez.
    screen_by_time(&k, |t| if t < 100 { 1 } else { 2 });
    let o = wait(&k, 6000);
    assert!(early(&o) && (1500..3000).contains(&o.steps[0].ms), "{o:?}");
}

#[test]
fn beklemeden_once_degisen_ekran_sonuna_kadar_beklenmez() {
    // Adim ekrani aninda degistirir; bekleme boyunca ekran sabittir.
    let go = |son: &[Action], degis: bool| {
        let k = kit(Mode::Drive);
        // Sahte ekran her girdide degisir; ozet burada elle belirlenir.
        k.fake.with(|w| w.on_capture = Some(Box::new(move |w| w.hash = if degis && !w.sent.is_empty() { 77 } else { 5 })));
        let id = Some(k.look().id);
        let mut a = vec![typed("x"), Action::Wait { ms: 4000 }];
        a.extend_from_slice(son);
        k.engine.act(id, a)
    };
    let o = go(&[], true);
    assert!(o.ok() && (1500..3000).contains(&o.steps[1].ms), "{o:?}");
    assert_eq!(o.settle_ms, 0, "bekleme durulmayi zaten gordu");
    // Hic degismediyse ya da ardindan is varsa tam sure beklenir.
    assert!(go(&[], false).steps[1].ms >= 4000);
    assert!(go(&[Action::Wait { ms: 0 }], true).steps[1].ms >= 4000);
}

#[test]
fn degismeyen_ve_hep_degisen_ekran_sonuna_kadar_beklenir() {
    let still = kit(Mode::Drive);
    let video = kit(Mode::Drive);
    video.fake.with(|w| w.animate = true);
    // Imlec: iki ekran arasinda gidip gelir.
    let caret = kit(Mode::Drive);
    screen_by_time(&caret, |t| (t / 530 % 2) as u64);
    // Imlec ~1,6 sn sonra yanar halde durur: yeni bir ekran degil.
    let stopped = kit(Mode::Drive);
    screen_by_time(&stopped, |t| (t.min(1600) / 530 % 2) as u64);
    // Tek yanip sonme: ayni ekrana donus.
    let blink = kit(Mode::Drive);
    screen_by_time(&blink, |t| u64::from((300..700).contains(&t)));
    std::thread::scope(|s| {
        for (name, k) in
            [("sabit", &still), ("video", &video), ("imlec", &caret), ("duran imlec", &stopped), ("tek", &blink)]
        {
            s.spawn(move || {
                let o = wait(k, 3500);
                assert!(!early(&o) && o.steps[0].ms >= 3500, "{name}: {o:?}");
            });
        }
    });
}

#[test]
fn model_dusunurken_biten_yukleme_beklenmez() {
    let go = |sonra: u64| {
        let k = kit(Mode::Drive);
        k.fake.with(|w| w.hash = 5);
        k.look();
        // Bakis ile bekleme arasinda degisir, bekleme boyunca sabittir.
        k.fake.with(|w| w.hash = sonra);
        wait(&k, 4000)
    };
    let o = go(6);
    assert!(early(&o) && (1500..3000).contains(&o.steps[0].ms), "{o:?}");
    assert!(!early(&go(5)), "degismeyen ekran sonuna kadar beklenir");
}

#[test]
fn yeni_ekranda_yanip_sonen_imlec_beklemeyi_uzatmaz() {
    let k = kit(Mode::Drive);
    // 600 ms'de yuklenir; yeni ekranin yazi kutusunda imlec yanip soner.
    screen_by_time(&k, |t| if t < 600 { 1 } else { 2 + (t / 500 % 2) as u64 });
    let o = wait(&k, 8000);
    assert!(early(&o) && (1700..3500).contains(&o.steps[0].ms), "{o:?}");
    // Uc ve daha cok hal arasinda donen ekran (yukleme animasyonu) durulmus sayilmaz.
    let k = kit(Mode::Drive);
    screen_by_time(&k, |t| if t < 300 { 1 } else { 2 + (t / 400 % 3) as u64 });
    assert!(!early(&wait(&k, 4000)));
}

#[test]
fn hep_oynayan_ekranda_yeni_sayfanin_ogeleri_durulunca_biter() {
    let k = kit(Mode::Drive);
    screen_by_time(&k, |t| t as u64 / 50);
    let f = k.fake.clone();
    std::thread::scope(|s| {
        let id = k.look().id;
        s.spawn(move || {
            std::thread::sleep(Duration::from_millis(700));
            f.with(|w| w.elements[0].name = "Yeni sayfa".into());
        });
        let o = k.engine.act(Some(id), vec![Action::Wait { ms: 8000 }]);
        assert!(early(&o) && (1800..4500).contains(&o.steps[0].ms), "{o:?}");
    });
}

/// Zamana (ms) gore ogeleri de degisen sayfa: model `eski` sayfayi gormus, sonra beklemistir.
fn sayfa_bekle(eski: usize, f: impl Fn(u128) -> (u64, Vec<Element>) + Send + 'static) -> ActOutcome {
    let k = kit(Mode::Drive);
    k.fake.with(|w| (w.hash, w.elements) = (5, ogeler("Eski", eski)));
    k.look();
    let bas = std::time::Instant::now();
    k.fake.with(|w| w.on_capture = Some(Box::new(move |w| (w.hash, w.elements) = f(bas.elapsed().as_millis()))));
    wait(&k, 6000)
}
fn ogeler(ad: &str, n: usize) -> Vec<Element> {
    (1..=n as u32).map(|i| element(i, "link", &format!("{ad} {}", char::from(b'a' + i as u8)), 10 + i as i32, &[])).collect()
}

#[test]
fn yeni_icerik_gelince_bekleme_erken_biter() {
    let sure = |o: ActOutcome| {
        assert!(early(&o), "{o:?}");
        o.steps[0].ms
    };
    // Eski sureler en az 1500 ms, oynayan ekranda en az 2000 ms beklerdi.
    let hazir = sure(sayfa_bekle(20, |t| if t < 200 { (5, ogeler("Eski", 20)) } else { (6, ogeler("Yeni", 20)) }));
    let oynayan = sure(sayfa_bekle(20, |t| (1000 + t as u64, ogeler(if t < 200 { "Eski" } else { "Yeni" }, 20))));
    println!("bekleme: hazir sayfa {hazir} ms (eski en az 1500), oynayan sayfa {oynayan} ms (eski en az 2000)");
    assert!((900..1400).contains(&hazir) && (1200..1900).contains(&oynayan), "{hazir} {oynayan}");
}

#[test]
fn yarim_yuklenmis_sayfa_erken_bitirmez() {
    // Iskelet 200 ms'de, icerik ondan 600-800 ms sonra gelir.
    let iskeletler: [(&str, fn() -> Vec<Element>); 5] = [
        ("bos", Vec::new),
        ("az oge", || ogeler("Menü", 8)),
        ("ayni ogeler", || ogeler("Eski", 20)),
        ("birkac yeni", || [ogeler("Eski", 17), ogeler("Menü", 3)].concat()),
        ("yukleniyor", || [ogeler("Menü", 19), vec![element(30, "text", "YÜKLENİYOR…", 5, &[])]].concat()),
    ];
    std::thread::scope(|s| {
        for (ad, iskelet) in iskeletler {
            for icerik in [800, 1000] {
                s.spawn(move || {
                    let o = sayfa_bekle(20, move |t| match t {
                        0..200 => (5, ogeler("Eski", 20)),
                        t if t < icerik => (6, iskelet()),
                        _ => (7, ogeler("Yeni", 20)),
                    });
                    let son = &o.observation.as_ref().unwrap().elements;
                    assert!(early(&o) && son[0].name.starts_with("Yeni") && o.steps[0].ms >= icerik as u64 + 500, "{ad} {icerik}: {o:?}");
                });
            }
        }
    });
    // Hic degismeyen ve hep iskelet kalan ekran.
    assert!(!early(&sayfa_bekle(20, |_| (5, ogeler("Eski", 20)))));
    let o = sayfa_bekle(20, |t| if t < 200 { (5, ogeler("Eski", 20)) } else { (6, ogeler("Menü", 8)) });
    assert!(early(&o) && o.steps[0].ms >= 1500, "{o:?}");
}

#[test]
fn one_gelen_pencere_degisim_sayilir() {
    let k = kit(Mode::Drive);
    let f = k.fake.clone();
    std::thread::scope(|s| {
        s.spawn(move || {
            std::thread::sleep(Duration::from_millis(500));
            f.with(|w| w.front = Some(2));
        });
        let o = wait(&k, 6000);
        assert!(early(&o) && o.steps[0].ms < 3500, "{o:?}");
        assert_eq!(o.observation.unwrap().window.unwrap().hwnd, 2);
    });
}

#[test]
fn kisa_bekleme_ekrana_bakmadan_uyur() {
    let k = kit(Mode::Drive);
    let o = wait(&k, 900);
    assert!(!early(&o) && (900..1400).contains(&o.steps[0].ms), "{o:?}");
    // Tek yakalama sondaki bakistir.
    assert_eq!(k.fake.with(|w| w.captured.len()), 1);
}

#[test]
fn yakalama_hatasi_beklemeyi_bozmaz() {
    let k = kit(Mode::Drive);
    k.fake.with(|w| w.capture_error = Some(Error::Os("yok".into())));
    let o = wait(&k, 2500);
    assert!(!early(&o) && o.steps[0].ms >= 2500, "{o:?}");

    // Gecici hata: sonra gelen degisim yine gorulur, hata sabitlik sayilmaz.
    let k = kit(Mode::Drive);
    let start = std::time::Instant::now();
    k.fake.with(|w| {
        w.on_capture = Some(Box::new(move |w| {
            let t = start.elapsed().as_millis();
            w.hash = if t < 400 { 1 } else { 2 };
            w.capture_error = (700..1500).contains(&t).then_some(Error::Timeout);
        }))
    });
    let o = wait(&k, 8000);
    assert!(early(&o) && (2150..5000).contains(&o.steps[0].ms), "{o:?}");

    // Yakalama parcacigi cokerse de sureye doner.
    let k = kit(Mode::Drive);
    k.fake.with(|w| w.on_capture = Some(Box::new(|w| {
        w.on_capture = None;
        panic!("sahte yakalama panigi")
    })));
    let o = wait(&k, 2000);
    assert!(!early(&o) && o.steps[0].ms >= 2000, "{o:?}");
}

#[test]
fn donmus_yakalama_beklemeyi_kesmeyi_geciktirmez() {
    for way in 0..3 {
        let k = kit(Mode::Drive);
        k.fake.with(|w| w.capture_delay = Duration::from_secs(3));
        let opts = ActOptions::default();
        std::thread::scope(|s| {
            let (stop, cancel) = (k.stop.clone(), opts.cancel.clone());
            s.spawn(move || {
                std::thread::sleep(Duration::from_millis(400));
                match way {
                    0 => stop.stop(),
                    1 => stop.pause(),
                    _ => cancel.cancel(),
                }
            });
            let o = k.engine.act_with(None, vec![Action::Wait { ms: 9000 }], &opts);
            match way {
                0 => assert_eq!(err(&o, 0), &Error::Stopped),
                1 => assert_eq!(err(&o, 0), &Error::Paused),
                _ => assert!(blocked(&o, 0)),
            }
            assert!(o.total_ms < 1200 && o.observation.is_none(), "{o:?}");
        });
    }
}

// ---- liste suresi ----

fn budgets(k: &Kit) -> Vec<u128> {
    k.fake.with(|w| std::mem::take(&mut w.budgets)).iter().map(Duration::as_millis).collect()
}

#[test]
fn yavas_liste_ikinci_denemede_gelir_ve_hatirlanir() {
    let k = kit(Mode::Drive);
    assert_eq!(k.look().elements.len(), 4);
    assert_eq!(budgets(&k), [250], "hizli pencere tek denemede kalir");
    k.fake.with(|w| w.list_needs = Duration::from_millis(500));
    let o = k.look();
    assert!(o.elements.len() == 4 && o.notes.is_empty(), "{o:?}");
    assert_eq!(budgets(&k), [250, 1000]);
    let o = k.look();
    assert_eq!(budgets(&k), [1250], "yavasligi bilinen pencerede kisa deneme yok");
    assert!(o.elements.len() == 4 && o.timing.list_ms < 900, "{:?}", o.timing);
}

#[test]
fn ogesiz_pencere_her_bakista_uzamaz() {
    let k = kit(Mode::Drive);
    k.fake.with(|w| w.elements.clear());
    let o = k.look();
    assert!(o.notes.iter().any(|n| n.contains("öğe bildirmiyor")), "{:?}", o.notes);
    assert_eq!(budgets(&k), [250, 1000]);
    k.look();
    assert_eq!(budgets(&k), [250]);
    // Yeni icerik (baslik) yeniden denenir; sure dolmasi "oge yok" diye anlatilmaz.
    k.fake.with(|w| {
        w.win(1).title = "Yeni".into();
        w.list_needs = Duration::from_secs(9);
    });
    let o = k.look();
    assert!(o.notes.iter().any(|n| n.contains("süre doldu")), "{:?}", o.notes);
    assert!(o.timing.list_ms < 1600, "{:?}", o.timing);
    assert_eq!(budgets(&k), [250, 1000]);
    assert!(k.look().timing.list_ms < 600);
}

#[test]
fn durdurma_uzun_listeyi_beklemez() {
    let k = kit(Mode::Drive);
    k.fake.with(|w| w.list_needs = Duration::from_secs(9));
    let s = k.stop.clone();
    let start = std::time::Instant::now();
    let r = std::thread::scope(|t| {
        t.spawn(move || {
            std::thread::sleep(Duration::from_millis(400));
            s.stop();
        });
        k.engine.observe(&ObserveOptions::default())
    });
    assert!(matches!(r, Err(Error::Stopped)), "{r:?}");
    assert!(start.elapsed() < Duration::from_millis(800), "{:?}", start.elapsed());
}

// ---- hedefi yenileme ----

#[test]
fn pencere_tasinsa_da_ayni_ogeye_basilir() {
    let k = kit(Mode::Drive);
    let id = k.look().id;
    k.fake.with(|w| w.win(1).rect.x += 5);
    let o = k.engine.act(Some(id), vec![point(20, 60)]);
    assert!(o.ok(), "{o:?}");
    assert_eq!(k.fake.sent(), ["tik 20,60 Left 1"]);
    // Kaydirma da yalniz noktadaki oge ayniysa.
    for (at, ok) in [((20, 60), true), ((500, 500), false)] {
        let k = kit(Mode::Drive);
        let id = k.look().id;
        k.fake.with(|w| w.win(1).rect.x += 5);
        let o = k.engine.act(Some(id), vec![Action::Scroll { dx: 0, dy: 1, at: Some(at) }]);
        assert_eq!(o.ok(), ok, "{o:?}");
        assert_eq!(k.fake.sent().len(), usize::from(ok));
    }
    // Noktanin ustune baska oge geldiyse basilmaz.
    let k = kit(Mode::Drive);
    let id = k.look().id;
    k.fake.with(|w| {
        w.win(1).rect.x += 5;
        let mut e = element(8, "button", "Baska", 0, &[]);
        e.rect = Rect { x: 0, y: 30, w: 500, h: 60 };
        w.elements.insert(0, e);
    });
    assert!(stale(&k.engine.act(Some(id), vec![point(20, 60)]), 0));
    assert!(k.fake.sent().is_empty());
}

#[test]
fn tazelenen_oge_bir_kez_yeniden_aranir() {
    let run = |misses: usize, a: Vec<Action>, change: fn(&mut World)| {
        let k = kit(Mode::Drive);
        let id = k.look().id;
        k.fake.with(|w| {
            w.refind_misses = misses;
            change(w);
        });
        (k.engine.act(Some(id), a), k)
    };
    let (o, k) = run(1, vec![click(1)], |_| {});
    assert!(o.ok() && k.fake.sent() == ["oge Kaydet Invoke -"], "{o:?}");
    let (o, k) = run(1, vec![point(20, 60)], |_| {});
    assert!(o.ok() && k.fake.sent() == ["tik 20,60 Left 1"], "{o:?}");
    // En cok bir kez; baska ada, kimlige, parolaya donusen ya da iki kez gorunen oge ayni sayilmaz.
    let changes: [(usize, fn(&mut World)); 6] = [
        (2, |_| {}),
        (1, |w| w.elements[0].name = "Gonder".into()),
        (1, |w| w.elements[0].runtime_id = vec![77]),
        (1, |w| w.elements[0].password = true),
        (1, |w| w.elements.push(w.elements[0].clone())),
        (1, |w| w.front = Some(2)),
    ];
    for (i, (misses, change)) in changes.into_iter().enumerate() {
        let (o, k) = run(misses, vec![click(1)], change);
        assert!(stale(&o, 0), "{i}: {o:?}");
        assert!(k.fake.sent().is_empty(), "{i}");
    }
    // Devre disi kalmissa da basilmaz.
    let (o, k) = run(1, vec![click(1)], |w| w.elements[0].enabled = false);
    assert!(!o.ok() && k.fake.sent().is_empty());
    // Risk tazelenen hedefle olculur ve onay yine sorulur.
    let k = confirm_kit();
    let id = k.look().id;
    k.fake.with(|w| w.refind_misses = 1);
    assert!(k.engine.act(Some(id), vec![click(1)]).ok());
    assert_eq!(k.fake.with(|w| w.asked.len()), 1);
    // Onay beklerken kaybolan hedef yenilenmez.
    let k = confirm_kit();
    k.fake.with(|w| w.on_confirm = Some(Box::new(|w| w.refind_misses = 1)));
    assert!(stale(&k.go(vec![click(1)]), 0));
    assert!(k.fake.sent().is_empty());
    // Partide girdi gittikten sonra koordinat yenilenmez, numara yenilenir.
    for (a, ok) in [(point(20, 60), false), (click(2), true)] {
        let k = kit(Mode::Drive);
        k.fake.with(|w| w.on_send = Some(Box::new(|w| w.refind_misses = usize::from(w.sent.len() == 1))));
        let o = k.go(vec![click(1), a]);
        assert_eq!(o.ok(), ok, "{o:?}");
        assert_eq!(k.fake.sent().len(), 1 + usize::from(ok));
    }
}

#[test]
fn onceki_bakisin_numarasi_girdi_yoksa_gecer() {
    let k = kit(Mode::Drive);
    let (a, _) = (k.look().id, k.look().id);
    // Taninmayan nokta ve odagi bilinmeyen yazi eski bakisla gitmez.
    for x in [point(500, 500), typed("x"), press("enter")] {
        assert!(stale(&k.engine.act(Some(a), vec![x]), 0));
    }
    assert!(k.engine.act(Some(a), vec![click(1)]).ok());
    // Girdi gitti: o bakis artik hic kullanilamaz.
    assert!(stale(&k.engine.act(Some(a), vec![click(1)]), 0));
    assert_eq!(k.fake.sent().len(), 1);

    let k = kit(Mode::Drive);
    let (a, _) = (k.look().id, k.look().id);
    k.fake.with(|w| w.elements[0].name = "Sil".into());
    assert!(stale(&k.engine.act(Some(a), vec![click(1)]), 0));
    assert!(k.fake.sent().is_empty());

    // Partinin kendi tiklamasindan sonra yazi her zamanki gibi odaga gider.
    let k = kit(Mode::Drive);
    let (a, _) = (k.look().id, k.look().id);
    assert!(k.engine.act(Some(a), vec![click(4), typed("x")]).ok());
    assert_eq!(k.fake.sent(), ["tik 60,140 Left 1", "yaz x"]);

    // Yazi: odak modelin gordugu ogedeyse ve sayfa (baslik) ayniysa.
    let focus: [(fn(&mut World), bool); 3] =
        [(|_| {}, true), (|w| w.focused = Some(w.elements[3].clone()), false), (|w| w.win(1).title = "B".into(), false)];
    for (change, ok) in focus {
        let k = kit(Mode::Drive);
        k.fake.with(|w| w.elements[2].focused = true);
        let (a, _) = (k.look().id, k.look().id);
        k.fake.with(change);
        let o = k.engine.act(Some(a), vec![typed("x")]);
        assert_eq!(o.ok(), ok, "{o:?}");
        assert_eq!(k.fake.sent().len(), usize::from(ok));
    }
}

#[test]
fn gunluk_eski_nedenini_kodla_yazar() {
    let p = std::env::temp_dir().join(format!("motor-neden-{}.jsonl", std::process::id()));
    let _ = std::fs::remove_file(&p);
    let k = kit_cfg(Config { log_path: Some(p.clone()), ..config(Mode::Drive) });
    let id = k.look().id;
    k.fake.with(|w| w.refind_misses = 1);
    assert!(k.engine.act(Some(id), vec![click(1)]).ok());
    let id = k.look().id;
    k.fake.with(|w| w.front = Some(2));
    assert!(stale(&k.engine.act(Some(id), vec![click(1)]), 0));
    let log = std::fs::read_to_string(&p).unwrap();
    let _ = std::fs::remove_file(&p);
    assert!(log.contains("\"neden\":\"onde_degil\"") && log.contains("\"yenilendi\":true"), "{log}");
    assert!(log.contains("\"liste\":\"dolu\""), "{log}");
}

#[test]
fn bakista_da_arkada_olan_pencere_one_getirilir() {
    let bak = |k: &Kit| {
        k.fake.with(|w| w.front = Some(2));
        let opt = ObserveOptions { window: Some(1), ..Default::default() };
        k.engine.observe(&opt).unwrap().id
    };
    let k = kit(Mode::Drive);
    let id = bak(&k);
    assert!(k.engine.act(Some(id), vec![click(1)]).ok());
    assert_eq!(k.fake.sent(), ["one 1", "oge Kaydet Invoke -"]);
    // Bakistan sonra baska pencereye gecildiyse, ayni uygulamanin iletisi ya da yonetici penceresi
    // ondeyse ve pencere bakista ondeyken arkaya dustuyse kullanicinin isine karisilmaz.
    let changes: [fn(&mut World); 3] =
        [|w| w.front = None, |w| w.win(2).pid = w.win(1).pid, |w| w.win(2).elevated = true];
    for (i, change) in changes.into_iter().enumerate() {
        let k = kit(Mode::Drive);
        let id = bak(&k);
        k.fake.with(change);
        assert!(stale(&k.engine.act(Some(id), vec![click(1)]), 0), "{i}");
        assert!(k.fake.sent().is_empty(), "{i}");
    }
    // One gelen pencerede hedef artik baskaysa basilmaz.
    let k = kit(Mode::Drive);
    let id = bak(&k);
    k.fake.with(|w| w.elements[0].name = "Sil".into());
    assert!(stale(&k.engine.act(Some(id), vec![click(1)]), 0));
    assert_eq!(k.fake.sent(), ["one 1"]);
}

// ---- canli gosterim ----

#[test]
fn adim_gonderilmeden_gosterilir_ve_bitince_kalkar() {
    let k = kit(Mode::Drive);
    let o = k.go(vec![
        click(1),
        Action::ClickPoint { x: 20, y: 60, button: Button::Left, count: 2 },
        Action::SetText { no: 3, text: "cokgizli".into() },
        typed("dahagizli"),
        press("ctrl+s"),
        press("x"),
        Action::Scroll { dx: 0, dy: 1, at: None },
        Action::OpenApp { name: "hesap".into() },
        Action::OpenUrl { url: "https://a.b/?q=gizli".into() },
    ]);
    assert!(o.ok(), "{o:?}");
    let cues = k.fake.with(|w| w.cues.clone());
    let text: Vec<&str> = cues.iter().map(|c| c.0.as_str()).collect();
    assert_eq!(
        text,
        [
            "Tıklıyor|Kaydet 10,10,100,20", "-",
            "Çift tıklıyor|Tuval 10,50,100,20", "-",
            "Yazıyor| 10,90,100,20", "-",
            "Yazıyor| 10,90,100,20", "-",
            "Ctrl+S| 10,90,100,20", "-",
            "Tuşa basıyor| 10,90,100,20", "-",
            "Kaydırıyor| 500,400,1,1", "-",
            "Açıyor|hesap", "-",
            "Adres açıyor|", "-",
        ]
    );
    // Her gosterim kendi girdisinden once, kaldirma sonra.
    for (i, pair) in cues.chunks(2).enumerate() {
        assert_eq!((pair[0].1, pair[1].1), (i, i + 1), "{i}");
    }
}

#[test]
fn gosterim_hatada_ve_panikte_kalkar() {
    let k = kit(Mode::Drive);
    k.fake.with(|w| w.act_error = Some(Error::Timeout));
    assert!(!k.go(vec![click(1)]).ok());
    assert_eq!(k.fake.with(|w| w.cues.last().unwrap().0.clone()), "-");
    let k = kit(Mode::Drive);
    let id = k.look().id;
    k.fake.with(|w| w.panic_on_send = true);
    assert!(catch_unwind(AssertUnwindSafe(|| k.engine.act(Some(id), vec![click(2)]))).is_err());
    assert_eq!(k.fake.with(|w| w.cues.last().unwrap().0.clone()), "-");
    // Reddedilen adim hic gosterilmez.
    let k = confirm_kit();
    k.fake.with(|w| w.approve = false);
    k.go(vec![click(1)]);
    assert!(k.fake.with(|w| w.cues.is_empty()));
    // Goster kipi: kendi kendine soner.
    let k = kit(Mode::Guide);
    k.go(vec![click(1)]);
    assert_eq!(k.fake.with(|w| w.cues.clone()), [("Tıklıyor|Kaydet 10,10,100,20 soner".to_string(), 0)]);
}
#[test]
fn gosterge_varinca_basilir_ve_yolda_degisen_hedefe_basilmaz() {
    let k = kit(Mode::Drive);
    k.fake.with(|w| w.glide = Duration::from_millis(120));
    let t = std::time::Instant::now();
    assert!(k.go(vec![click(1)]).ok());
    assert!(t.elapsed() >= Duration::from_millis(120));
    let cues = k.fake.with(|w| w.cues.clone());
    assert_eq!(cues.iter().map(|c| c.1).collect::<Vec<_>>(), [0, 1], "bir kez gosterilir, girdiden once");
    // Imlec yoldayken kullanici durdurursa hic basilmaz.
    let k = kit(Mode::Drive);
    k.fake.with(|w| w.glide = Duration::from_millis(400));
    let s = k.stop.clone();
    let p = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        s.stop();
    });
    assert!(!k.go(vec![click(1)]).ok());
    p.join().unwrap();
    assert!(k.fake.sent().is_empty());
    // Yoldayken hedef yok olursa eski yerine basilmaz.
    let k = kit(Mode::Drive);
    k.fake.with(|w| w.glide = Duration::from_millis(400));
    let f = k.fake.clone();
    let p = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        f.with(|w| w.elements.retain(|e| e.no != 1));
    });
    assert!(!k.go(vec![click(1)]).ok());
    p.join().unwrap();
    assert!(k.fake.sent().is_empty(), "{:?}", k.fake.sent());
}
