//! Gercek kanca, UIA ve SendInput ile kayit -> oynatma. `goster_ve_tekrarla` fareyi ve klavyeyi ele
//! gecirir: ELLE calistirilir ve calisirken bilgisayara dokunulmaz.
//! `<test exe> ogret::canli::goster --ignored --nocapture`
//!
//! Kayit yalniz fiziksel girdi alir, o yuzden acilan kucuk pencerede kullanici kendisi gosterir.
//! Pencere ayri surectedir (bu exe'nin ikinci kopyasi): kendi surecimiz kayda ve motora kapalidir.
use super::*;
use motor::{Config, Parts};
use ortak::{Action, Confirm, ConfirmRequest, RiskContext};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::*;

const ORTAM: &str = "AJAN_OGRET_PENCERE";
const BASLIK: &str = "Ajan ogret testi";

unsafe extern "system" fn yordam(h: HWND, m: u32, a: WPARAM, b: LPARAM) -> LRESULT {
    match m {
        // "Tamam": yazilanlari (parolanin yalniz boyunu) basliga koyar.
        WM_COMMAND if a.0 & 0xffff == 7 => {
            let oku = |no| {
                let mut b = [0u16; 64];
                let n = GetDlgItemTextW(h, no, &mut b) as usize;
                String::from_utf16_lossy(&b[..n])
            };
            let _ = SetWindowTextW(h, &HSTRING::from(format!("{BASLIK}: {}/{}", oku(8), oku(9).chars().count())));
        }
        WM_CLOSE | WM_DESTROY => PostQuitMessage(0),
        _ => return DefWindowProcW(h, m, a, b),
    }
    LRESULT(0)
}

/// Yalniz `pencere_ac` ile, ayri surecte is yapar.
#[test]
#[ignore = "test penceresinin sureci; tek basina bir sey yapmaz"]
fn pencere_sureci() {
    let Ok(tur) = std::env::var(ORTAM) else { return };
    let saydam = tur == "saydam";
    unsafe {
        let ek = if saydam { WS_EX_LAYERED | WS_EX_NOACTIVATE } else { WS_EX_TOPMOST };
        let stil = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU;
        // Hazir iletisim sinifi: kayit istemez.
        let ust = CreateWindowExW(ek, w!("#32770"), &HSTRING::from(BASLIK), stil, 80, 80, 320, 240, None, None, None, None).unwrap();
        SetWindowLongPtrW(ust, GWLP_WNDPROC, yordam as *const () as isize);
        if saydam {
            SetLayeredWindowAttributes(ust, COLORREF(0), 1, LWA_ALPHA).unwrap();
        }
        let ekle = |sinif: PCWSTR, ad: &str, stil: u32, y: i32, no: isize| {
            let stil = WS_CHILD | WS_VISIBLE | WINDOW_STYLE(stil);
            CreateWindowExW(Default::default(), sinif, &HSTRING::from(ad), stil, 10, y, 200, 24, ust, HMENU(no as *mut _), None, None)
                .unwrap()
        };
        let (sekme, cerceve) = (WS_TABSTOP.0, WS_BORDER.0);
        ekle(w!("STATIC"), "Ad", 0, 5, 1);
        let ilk = ekle(w!("EDIT"), "", sekme | cerceve, 30, 8);
        ekle(w!("STATIC"), "Gizli", 0, 60, 2);
        ekle(w!("EDIT"), "", sekme | cerceve | ES_PASSWORD as u32, 85, 9);
        ekle(w!("BUTTON"), "Tamam", sekme, 125, 7);
        let _ = ShowWindow(ust, if saydam { SW_SHOWNOACTIVATE } else { SW_SHOW });
        if !saydam {
            let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(ilk);
        }
        // Ana test cokerse pencere ortada kalmasin.
        SetTimer(ust, 1, 180_000, None);
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() && m.message != WM_TIMER {
            if !IsDialogMessageW(ust, &m).as_bool() {
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }
        }
    }
}

struct Surec(Child);
impl Drop for Surec {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
fn pencere_ac(tur: &str) -> Surec {
    let mut c = Command::new(std::env::current_exe().unwrap());
    c.args(["ogret::canli::pencere_sureci", "--exact", "--ignored"]).env(ORTAM, tur).stdout(Stdio::null());
    Surec(c.spawn().unwrap())
}
fn baslik(d: &dyn Desktop) -> Option<String> {
    d.windows().ok()?.into_iter().map(|w| w.title).find(|t| t.starts_with(BASLIK))
}
fn bekle(ne: &str, saniye: u64, f: impl Fn() -> bool) {
    let son = Instant::now() + Duration::from_secs(saniye);
    while !f() {
        assert!(Instant::now() < son, "{ne}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

struct Evet;
impl Confirm for Evet {
    fn ask(&self, _: &ConfirmRequest, _: &StopToken, _: Duration) -> bool {
        true
    }
}

/// Gercek UIA: neredeyse saydam, etkinlesmeyen pencere; girdi gonderilmez.
#[test]
fn gercek_ogeler_kayitta_dogru_taninir() {
    let (u, d) = (ogeler::UiaElements::new(), ogeler::WinDesktop::new());
    let p = pencere_ac("saydam");
    let bul = || d.windows().unwrap().into_iter().find(|w| w.pid == p.0.id());
    bekle("pencere acilmadi", 20, || bul().is_some_and(|w| u.list(&w, 100, Duration::from_secs(2)).is_ok_and(|v| v.len() >= 5)));
    // Testler yonetici olarak calisiyorsa pencere de yuksek yetkilidir ve engellenir; burada alanlar sinaniyor.
    let w = ortak::WindowInfo { elevated: false, ..bul().unwrap() };
    let v = u.list(&w, 100, Duration::from_secs(5)).unwrap();
    let al = |rol: &str, ad: &str| v.iter().find(|e| e.role == rol && e.name == ad).unwrap_or_else(|| panic!("{ad}: {v:#?}"));
    let (ad, gizli) = (al("field", "Ad"), al("field", "Gizli"));
    assert!(!ad.password && gizli.password);
    assert_eq!(depo::Oge::yeni(al("button", "Tamam")), depo::Oge { rol: "button".into(), ad: "Tamam".into() });
    let ctx = |e| RiskContext { mode: Mode::Drive, window: Some(&w), element: None, focused: Some(e) };
    let yaz = Action::Type { text: "a".into() };
    assert_eq!(guvenlik::assess(&yaz, &ctx(ad)), ortak::Risk::Allow, "siradan alan kaydedilebilmeli");
    assert_ne!(guvenlik::assess(&yaz, &ctx(gizli)), ortak::Risk::Allow);
}

#[test]
#[ignore = "kullanicinin faresini ve klavyesini kullanir"]
fn goster_ve_tekrarla() {
    let (elements, desktop) = (Arc::new(ogeler::UiaElements::new()), Arc::new(ogeler::WinDesktop::new()));
    let o = Ogret::yeni(elements.clone(), desktop.clone(), None);
    let stop = StopToken::new();
    let nobet = Arc::new(giris::Guard::start(stop.clone()).unwrap());
    let n = nobet.clone();
    let engine = Arc::new(Engine::new(
        Parts {
            screen: Arc::new(giris::GdiScreen),
            input: Arc::new(giris::SendInputDevice::new(Default::default())),
            elements,
            desktop: desktop.clone(),
            confirm: Arc::new(Evet),
            risk: Arc::new(|a: &Action, c: &RiskContext| guvenlik::assess(a, c)),
            stop: stop.clone(),
            active: Arc::new(move |acik| n.set_active(acik)),
        },
        Config { mode: Mode::Drive, only_app: None, max_edge: 1280, confirm_timeout: Duration::from_secs(5), log_path: None },
    ));

    let p = pencere_ac("gorunur");
    bekle("pencere acilmadi", 20, || baslik(&*desktop).is_some());
    eprintln!("{}", o.basla(Arc::new(|s| eprintln!("{s}"))).unwrap());
    eprintln!("Pencerede: Ad alanina tikla, 'deneme' yaz, Tab, 'x1' yaz, Tamam'a tikla (60 sn).");
    bekle("gosterilmedi", 60, || baslik(&*desktop).is_some_and(|t| t.ends_with("/2")));
    let ozet = o.bitir(Some("canli test")).unwrap();
    eprintln!("{ozet}");
    assert!(ozet.contains("“deneme”") && ozet.contains("parola") && !ozet.contains("x1"));
    drop(p);

    let _p = pencere_ac("gorunur");
    bekle("pencere acilmadi", 20, || baslik(&*desktop).is_some());
    let m = o.oynat(&engine, &stop, "canli test", &|s| eprintln!("{s}")).unwrap();
    assert!(m.contains("devam"), "parolada durmali: {m}");
    let m = o.devam(&engine, &stop, &|s| eprintln!("{s}")).unwrap();
    eprintln!("{m}");
    bekle("sonuc gelmedi", 5, || baslik(&*desktop).is_some_and(|t| t.ends_with("deneme/0")));
    o.sil("canli test").unwrap();
}
