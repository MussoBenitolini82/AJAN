//! Yalniz testin kendi actigi pencereye karsi calisan testler. Pencere neredeyse saydamdir ve
//! etkinlesmez. Eylem yapan ya da odak degistirenler #[ignore]: elle calistirilir.
use crate::pencere::{bilgi, hwnd};
use crate::{genis, UiaElements, WinDesktop};
use ortak::{Desktop, Element, ElementAct, Elements, Error, StopToken, WindowInfo};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

const SURE: Duration = Duration::from_secs(5);
static TIK: AtomicU32 = AtomicU32::new(0);
static SIRA: Mutex<()> = Mutex::new(());

unsafe extern "system" fn yordam(h: HWND, m: u32, a: WPARAM, b: LPARAM) -> LRESULT {
    match m {
        WM_COMMAND if a.0 & 0xffff == 7 => {
            TIK.fetch_add(1, Ordering::SeqCst);
        }
        // Asili uygulama taklidi.
        WM_APP => std::thread::sleep(Duration::from_secs(4)),
        WM_DESTROY => PostQuitMessage(0),
        _ => return DefWindowProcW(h, m, a, b),
    }
    LRESULT(0)
}

struct Pencere {
    h: isize,
    parca: Option<std::thread::JoinHandle<()>>,
    _sira: MutexGuard<'static, ()>,
}
impl Pencere {
    fn ac() -> Self {
        let sira = SIRA.lock().unwrap_or_else(|e| e.into_inner());
        TIK.store(0, Ordering::SeqCst);
        let (tx, rx) = channel();
        let parca = std::thread::spawn(move || unsafe {
            let _f = crate::pencere::Fiziksel::new();
            let ins = GetModuleHandleW(None).unwrap();
            let sinif = WNDCLASSW {
                lpfnWndProc: Some(yordam),
                hInstance: ins.into(),
                lpszClassName: w!("OgelerTest"),
                ..Default::default()
            };
            RegisterClassW(&sinif);
            let ust = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_NOACTIVATE,
                w!("OgelerTest"),
                w!("ogeler test"),
                WS_OVERLAPPED | WS_CAPTION,
                40,
                40,
                420,
                320,
                None,
                None,
                ins,
                None,
            )
            .unwrap();
            SetLayeredWindowAttributes(ust, COLORREF(0), 1, LWA_ALPHA).unwrap();
            let ekle = |sinif: PCWSTR, metin: &str, stil: u32, y: i32, id: isize| {
                let m = genis(metin);
                let stil = WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(stil);
                let id = HMENU(id as *mut _);
                CreateWindowExW(Default::default(), sinif, PCWSTR(m.as_ptr()), stil, 10, y, 200, 25, ust, id, ins, None)
                    .unwrap();
            };
            ekle(w!("BUTTON"), "Tamam", 0, 10, 7);
            ekle(w!("EDIT"), "ilk", ES_AUTOHSCROLL as u32, 50, 8);
            ekle(w!("EDIT"), "cokgizli", ES_PASSWORD as u32, 90, 9);
            ekle(w!("EDIT"), "sabit", ES_READONLY as u32, 130, 10);
            ekle(w!("BUTTON"), "Kapali", WS_DISABLED.0, 170, 11);
            ekle(w!("EDIT"), &"uzun ".repeat(100), ES_READONLY as u32, 210, 12);
            let _ = ShowWindow(ust, SW_SHOWNOACTIVATE);
            tx.send(ust.0 as isize).unwrap();
            let mut m = MSG::default();
            while GetMessageW(&mut m, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }
        });
        Self { h: rx.recv().unwrap(), parca: Some(parca), _sira: sira }
    }
    fn bilgi(&self) -> WindowInfo {
        bilgi(self.h).unwrap()
    }
    fn gonder(&self, m: u32) {
        unsafe { PostMessageW(hwnd(self.h), m, None, None) }.unwrap();
    }
    fn kapat(&mut self) {
        if let Some(p) = self.parca.take() {
            self.gonder(WM_CLOSE);
            p.join().unwrap();
        }
    }
}
impl Drop for Pencere {
    fn drop(&mut self) {
        self.kapat();
    }
}

fn bul(v: &[Element], f: impl Fn(&Element) -> bool) -> &Element {
    v.iter().find(|e| f(e)).unwrap_or_else(|| panic!("{v:#?}"))
}

#[test]
fn liste_parolayi_okumaz() {
    let mut p = Pencere::ac();
    let u = UiaElements::test_icin();
    let v = u.list(&p.bilgi(), 100, SURE).unwrap();
    assert!(v.iter().enumerate().all(|(i, e)| e.no == i as u32 + 1 && !e.rect.is_empty() && e.hwnd == p.h));
    assert!(!format!("{v:?}").contains("cokgizli"));
    let parola = bul(&v, |e| e.password);
    assert!(parola.value.is_none() && !parola.acts.contains(&ElementAct::SetValue));
    let alan = bul(&v, |e| e.value.as_deref() == Some("ilk"));
    assert!(alan.role == "field" && alan.acts.contains(&ElementAct::SetValue));
    assert!(!bul(&v, |e| e.value.as_deref() == Some("sabit")).acts.contains(&ElementAct::SetValue));
    let uzun = bul(&v, |e| e.value.as_deref().is_some_and(|d| d.starts_with("uzun")));
    assert!(uzun.value.as_deref().unwrap().ends_with('…'));
    assert_eq!(u.full_value(uzun).unwrap(), Some("uzun ".repeat(100)));
    assert_eq!(u.full_value(parola).unwrap(), None);
    let dugme = bul(&v, |e| e.name == "Tamam");
    assert!(dugme.role == "button" && dugme.acts.contains(&ElementAct::Invoke) && dugme.no < alan.no);
    assert!(!bul(&v, |e| e.name == "Kapali").enabled);
    assert_eq!(u.list(&p.bilgi(), 2, SURE).unwrap().len(), 2);

    // Yeniden bulma: tasinan oge, degisen ad, parola, kapanan pencere.
    let eski = dugme.clone();
    let _f = crate::pencere::Fiziksel::new(); // SetWindowPos de fiziksel piksel alsin
    unsafe { SetWindowPos(hwnd(p.h), None, 90, 70, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER) }.unwrap();
    let yeni = u.refind(&eski).unwrap();
    assert_eq!((yeni.rect.x - eski.rect.x, yeni.rect.y - eski.rect.y), (50, 30));
    assert!(matches!(u.refind(&Element { name: "Sil".into(), ..eski.clone() }), Err(Error::Stale(_))));
    assert!(u.refind(parola).unwrap().value.is_none());
    p.kapat();
    assert!(matches!(u.refind(&eski), Err(Error::Stale(_))));
}

#[test]
fn agacta_arama_da_bulur() {
    let p = Pencere::ac();
    let v = UiaElements::test_icin().list(&p.bilgi(), 100, SURE).unwrap();
    let o = bul(&v, |e| e.name == "Tamam");
    // Baska istemci: elinde canli baglanti yok, yalniz pencere kimligi var.
    let u = UiaElements::test_icin();
    u.list(&p.bilgi(), 0, SURE).unwrap();
    assert_eq!(&u.refind(o).unwrap(), o);
}

/// Her yol ayni pencerede ayni korumayla calisir; hatirlanan yolla da oge yeniden bulunur.
#[test]
fn hatirlanan_yol_ayni_ogeleri_verir() {
    let p = Pencere::ac();
    let w = p.bilgi();
    let u = UiaElements::test_icin();
    let beklenen = u.list(&w, 100, SURE).unwrap();
    for yol in ["Genis", "Parca"] {
        let u = UiaElements::test_icin();
        u.yol_sec(&w, yol);
        let v = u.list(&w, 100, SURE).unwrap();
        assert_eq!(v, beklenen, "{yol}");
        assert!(!format!("{v:?}").contains("cokgizli"));
        // Canli baglantisi olmayan istemci ogeyi ayni yoldan arar.
        let baska = UiaElements::test_icin();
        baska.yol_sec(&w, yol);
        let o = bul(&v, |e| e.name == "Tamam");
        assert_eq!(&baska.refind(o).unwrap(), o, "{yol}");
    }
    // Gomulu icerigi olmayan pencerede ise yaramayan yol digerlerine birakir.
    let u = UiaElements::test_icin();
    u.yol_sec(&w, "Ic");
    assert_eq!(u.list(&w, 100, SURE).unwrap(), beklenen);
}

#[test]
fn asili_pencere_uzun_denemede_de_sinirli() {
    let p = Pencere::ac();
    let u = UiaElements::test_icin();
    let w = p.bilgi();
    p.gonder(WM_APP);
    std::thread::sleep(Duration::from_millis(100));
    let t = Instant::now();
    assert_eq!(u.list(&w, 50, Duration::from_millis(1000)), Err(Error::Timeout));
    assert!(t.elapsed() < Duration::from_millis(1400), "{:?}", t.elapsed());
}

#[test]
fn asili_pencere_zaman_asimina_ugrar() {
    let p = Pencere::ac();
    let u = UiaElements::test_icin();
    let w = p.bilgi();
    p.gonder(WM_APP);
    std::thread::sleep(Duration::from_millis(100));
    let t = Instant::now();
    assert_eq!(u.list(&w, 50, Duration::from_millis(400)), Err(Error::Timeout));
    assert!(t.elapsed() < Duration::from_millis(700));
    assert!(WinDesktop::new().windows().is_ok());
    assert!(t.elapsed() < Duration::from_millis(1500));
}

#[test]
#[ignore]
fn eylem_kendi_penceremde() {
    let p = Pencere::ac();
    let (u, t) = (UiaElements::test_icin(), StopToken::new());
    let v = u.list(&p.bilgi(), 100, SURE).unwrap();
    let alan = bul(&v, |e| e.value.as_deref() == Some("ilk"));
    u.act(&t, alan, ElementAct::SetValue, Some("yeni şğı")).unwrap();
    assert_eq!(u.refind(alan).unwrap().value.as_deref(), Some("yeni şğı"));
    let yaz = |e: &Element| u.act(&t, e, ElementAct::SetValue, Some("x"));
    assert!(matches!(yaz(bul(&v, |e| e.password)), Err(Error::Blocked(_))));
    assert!(matches!(yaz(bul(&v, |e| e.value.as_deref() == Some("sabit"))), Err(Error::Blocked(_))));
    u.act(&t, bul(&v, |e| e.name == "Tamam"), ElementAct::Invoke, None).unwrap();
    let son = Instant::now() + SURE;
    while TIK.load(Ordering::SeqCst) == 0 && Instant::now() < son {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(TIK.load(Ordering::SeqCst), 1);
    let kapali = u.act(&t, bul(&v, |e| e.name == "Kapali"), ElementAct::Invoke, None);
    assert!(matches!(kapali, Err(Error::Blocked(_))));
    t.stop();
    assert_eq!(yaz(alan), Err(Error::Stopped));
}

/// Odagi kisa sure test penceresine alir.
#[test]
#[ignore]
fn one_getirme_kendi_penceremde() {
    let p = Pencere::ac();
    let d = WinDesktop::new();
    unsafe {
        let ex = GetWindowLongPtrW(hwnd(p.h), GWL_EXSTYLE) & !(WS_EX_NOACTIVATE.0 as isize);
        SetWindowLongPtrW(hwnd(p.h), GWL_EXSTYLE, ex);
        let _ = ShowWindow(hwnd(p.h), SW_SHOWMINNOACTIVE);
    }
    let w = p.bilgi();
    assert!(w.rect.is_empty());
    d.focus(&w).unwrap();
    assert_eq!(d.foreground().unwrap().unwrap().hwnd, p.h);
}
