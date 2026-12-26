//! Ust pencereler, surec kimligi ve one getirme.
//! Freefall (win/probe.rs) ve DeskDive (win32/focus.rs) uzerinden uyarlandi, MIT.
use crate::isci::Havuz;
use ortak::{Desktop, Error, Rect, Result, WindowInfo};
use std::collections::HashMap;
use std::ffi::c_void;
use std::time::{Duration, Instant};
use windows::core::PWSTR;
use windows::Win32::Foundation::{CloseHandle, BOOL, FILETIME, HANDLE, HWND, LPARAM, RECT, TRUE};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
use windows::Win32::System::Threading::{
    AttachThreadInput, GetCurrentThreadId, GetProcessTimes, OpenProcess, OpenProcessToken, QueryFullProcessImageNameW,
    WaitForSingleObject, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
};
use windows::Win32::UI::HiDpi::{
    SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, EnumChildWindows, EnumWindows, GetAncestor, GetClassNameW, GetForegroundWindow, GetSystemMetrics,
    GetWindowLongPtrW, GetWindowRect, GetWindowThreadProcessId, InternalGetWindowText, IsChild, IsHungAppWindow, IsIconic,
    IsWindow, IsWindowVisible, SetForegroundWindow, ShowWindowAsync, GA_ROOTOWNER, GWL_EXSTYLE, SM_CXVIRTUALSCREEN,
    SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SW_RESTORE, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
};

pub(crate) fn hwnd(h: isize) -> HWND {
    HWND(h as *mut c_void)
}

/// Bu parcacikta butun koordinatlar fiziksel piksel olsun; birakilinca eski haline doner.
pub(crate) struct Fiziksel(DPI_AWARENESS_CONTEXT);
impl Fiziksel {
    pub(crate) fn new() -> Self {
        Self(unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) })
    }
}
impl Drop for Fiziksel {
    fn drop(&mut self) {
        if !self.0 .0.is_null() {
            unsafe { SetThreadDpiAwarenessContext(self.0) };
        }
    }
}

struct Tutamac(HANDLE);
impl Drop for Tutamac {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

#[derive(Clone)]
struct Surec {
    /// 0: okunamadi ya da surec bitti.
    baslangic: u64,
    exe: String,
    yuksek: bool,
}

fn surec(pid: u32) -> Surec {
    // Okunamayan her sey guvenli yone yazilir: yuksek yetkili say.
    let mut s = Surec { baslangic: 0, exe: String::new(), yuksek: true };
    unsafe {
        let ac = |erisim| OpenProcess(erisim, false, pid);
        let Ok(p) = ac(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE)
            .or_else(|_| ac(PROCESS_QUERY_LIMITED_INFORMATION))
        else {
            return s;
        };
        let p = Tutamac(p);
        let mut t = [FILETIME::default(); 4];
        let [a, b, c, d] = &mut t;
        // Acik tutamac yuzunden duran ama bitmis surec canli sayilmaz.
        let bitti = WaitForSingleObject(p.0, 0).0 == 0;
        if !bitti && GetProcessTimes(p.0, a, b, c, d).is_ok() {
            s.baslangic = (t[0].dwHighDateTime as u64) << 32 | t[0].dwLowDateTime as u64;
        }
        let mut buf = [0u16; 1024];
        let mut n = buf.len() as u32;
        if QueryFullProcessImageNameW(p.0, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut n).is_ok() {
            s.exe = exe_adi(&String::from_utf16_lossy(&buf[..n as usize]));
        }
        let mut jeton = HANDLE::default();
        if OpenProcessToken(p.0, TOKEN_QUERY, &mut jeton).is_ok() {
            let jeton = Tutamac(jeton);
            let mut e = TOKEN_ELEVATION::default();
            let boy = size_of::<TOKEN_ELEVATION>() as u32;
            if GetTokenInformation(jeton.0, TokenElevation, Some((&raw mut e).cast()), boy, &mut 0).is_ok() {
                s.yuksek = e.TokenIsElevated != 0;
            }
        }
    }
    s
}

pub(crate) fn exe_adi(yol: &str) -> String {
    yol.rsplit(['\\', '/']).next().unwrap_or("").to_lowercase()
}

unsafe extern "system" fn topla(h: HWND, l: LPARAM) -> BOOL {
    (*(l.0 as *mut Vec<isize>)).push(h.0 as isize);
    TRUE
}

pub(crate) fn sinif(h: HWND) -> String {
    let mut buf = [0u16; 256];
    let n = unsafe { GetClassNameW(h, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

fn pid(h: HWND) -> u32 {
    let mut p = 0;
    unsafe { GetWindowThreadProcessId(h, Some(&mut p)) };
    p
}

/// Magaza uygulamasinin asil sureci: cerceve ApplicationFrameHost'undur, uygulama icindeki
/// CoreWindow'dur. Cerceve sinifi taklit edilebilir, o yuzden cagiran exe'yi de denetler.
fn barinan(h: HWND, cerceve_pid: u32) -> Option<u32> {
    let mut cocuk: Vec<isize> = Vec::new();
    let _ = unsafe { EnumChildWindows(h, Some(topla), LPARAM(&raw mut cocuk as isize)) };
    cocuk
        .into_iter()
        .map(hwnd)
        .filter(|c| sinif(*c) == "Windows.UI.Core.CoreWindow")
        .map(pid)
        .find(|c| *c != 0 && *c != cerceve_pid)
}

/// Gomulu tarayici penceresi (WebView2).
fn web_sinifi(s: &str) -> bool {
    s.starts_with("Chrome_WidgetWin") || s == "Chrome_RenderWidgetHostHWND"
}
/// Icerigi ust pencerenin agacina baglanmamis olabilen pencere.
fn ic_sinif(s: &str) -> bool {
    matches!(
        s,
        "Chrome_RenderWidgetHostHWND" | "Windows.UI.Core.CoreWindow" | "Microsoft.UI.Content.DesktopChildSiteBridge"
    )
}

/// Ust pencerenin gorunen icerik pencereleri: (tarayici, ic icerik). Ic ice iki pencere ayni
/// listede olmaz, yoksa ayni oge iki kez gelirdi.
pub(crate) fn icerik_pencereleri(h: isize) -> (Vec<isize>, Vec<isize>) {
    let mut cocuk: Vec<isize> = Vec::new();
    let _ = unsafe { EnumChildWindows(hwnd(h), Some(topla), LPARAM(&raw mut cocuk as isize)) };
    let gorunur = |c: isize| unsafe {
        let mut r = RECT::default();
        IsWindowVisible(hwnd(c)).as_bool()
            && GetWindowRect(hwnd(c), &mut r).is_ok()
            && r.right > r.left
            && r.bottom > r.top
    };
    let hepsi: Vec<(isize, String)> = cocuk
        .into_iter()
        .map(|c| (c, sinif(hwnd(c))))
        .filter(|(c, s)| (web_sinifi(s) || ic_sinif(s)) && gorunur(*c))
        .collect();
    let icinde = |ust: isize, c: isize| unsafe { IsChild(hwnd(ust), hwnd(c)) }.as_bool();
    let distakiler = |sinifi: fn(&str) -> bool| -> Vec<isize> {
        let v: Vec<isize> = hepsi.iter().filter(|(_, s)| sinifi(s)).map(|x| x.0).collect();
        v.iter().copied().filter(|c| !v.iter().any(|u| icinde(*u, *c))).collect()
    };
    (distakiler(web_sinifi), distakiler(ic_sinif))
}

/// DWM cercevesi: gorunmez golge kenarlari haric, fiziksel piksel.
fn cerceve(h: HWND) -> Rect {
    let mut r = RECT::default();
    unsafe {
        let boy = size_of::<RECT>() as u32;
        if DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, (&raw mut r).cast(), boy).is_err() {
            let _ = GetWindowRect(h, &mut r);
        }
    }
    Rect { x: r.left, y: r.top, w: r.right - r.left, h: r.bottom - r.top }
}

/// Sanal masaustunun tamami.
pub(crate) fn ekran() -> Rect {
    let _f = Fiziksel::new();
    let m = |i| unsafe { GetSystemMetrics(i) };
    Rect { x: m(SM_XVIRTUALSCREEN), y: m(SM_YVIRTUALSCREEN), w: m(SM_CXVIRTUALSCREEN), h: m(SM_CYVIRTUALSCREEN) }
}

/// pid ve start_time her zaman HWND'nin kendi surecidir; magaza uygulamalarinda yalniz `exe`
/// (ve yetki) icerideki uygulamadan gelir.
fn bilgi_ile(h: HWND, on: HWND, surec_al: &mut impl FnMut(u32) -> Surec) -> Option<WindowInfo> {
    if !unsafe { IsWindow(h) }.as_bool() {
        return None;
    }
    let p = pid(h);
    if p == 0 {
        return None;
    }
    let mut s = surec_al(p);
    if s.exe == "applicationframehost.exe" && sinif(h) == "ApplicationFrameWindow" {
        if let Some(ic) = barinan(h, p).map(&mut *surec_al) {
            // Okunamayan ic surec de yuksek yetkili sayilir.
            s.yuksek |= ic.yuksek;
            if !ic.exe.is_empty() {
                s.exe = ic.exe;
            }
        }
    }
    let mut buf = [0u16; 512];
    // Cekirdekten okunur: GetWindowTextW kendi penceremizde ileti yollar, arayuz motoru beklerken kilitlenir.
    let n = unsafe { InternalGetWindowText(h, &mut buf) };
    Some(WindowInfo {
        hwnd: h.0 as isize,
        pid: p,
        start_time: s.baslangic,
        exe: s.exe,
        title: String::from_utf16_lossy(&buf[..n.max(0) as usize]),
        // Simge durumundaki pencerenin ekranda yeri yoktur.
        rect: if unsafe { IsIconic(h) }.as_bool() { Rect::default() } else { cerceve(h) },
        foreground: h == on,
        elevated: s.yuksek,
    })
}

pub(crate) fn bilgi(h: isize) -> Option<WindowInfo> {
    let _f = Fiziksel::new();
    bilgi_ile(hwnd(h), unsafe { GetForegroundWindow() }, &mut surec)
}

pub(crate) fn on_pencere() -> Option<WindowInfo> {
    let h = unsafe { GetForegroundWindow() };
    (!h.is_invalid()).then(|| bilgi(h.0 as isize)).flatten()
}

/// Eski kayit ile canli pencere ayni surecin mi?
pub(crate) fn kimlik_denetle(eski: (u32, u64), canli: Option<&WindowInfo>) -> Result<()> {
    match canli {
        None => Err(Error::Stale("pencere kapanmis".into())),
        Some(c) if c.pid != eski.0 || c.start_time != eski.1 => {
            Err(Error::Stale("pencere artik baska bir surecin".into()))
        }
        Some(c) if c.start_time == 0 => Err(Error::Blocked("pencerenin sureci dogrulanamiyor".into())),
        Some(_) => Ok(()),
    }
}

pub(crate) fn pencereler() -> Result<Vec<WindowInfo>> {
    let _f = Fiziksel::new();
    let mut hepsi: Vec<isize> = Vec::new();
    unsafe { EnumWindows(Some(topla), LPARAM(&raw mut hepsi as isize)) }.map_err(|e| Error::Os(e.message()))?;
    let on = unsafe { GetForegroundWindow() };
    let ben = std::process::id();
    let mut bellek: HashMap<u32, Surec> = HashMap::new();
    let mut surec_al = |p: u32| bellek.entry(p).or_insert_with(|| surec(p)).clone();
    Ok(hepsi
        .into_iter()
        .map(hwnd)
        .filter(|h| pid(*h) != ben && aday(*h))
        .filter_map(|h| bilgi_ile(h, on, &mut surec_al))
        .filter(|w| !w.title.trim().is_empty())
        .filter(|w| !w.rect.is_empty() || unsafe { IsIconic(hwnd(w.hwnd)) }.as_bool())
        .collect())
}

/// Kullanicinin "pencere" dedigi sey mi: gorunur, pelerinsiz, arac penceresi ya da masaustu degil.
fn aday(h: HWND) -> bool {
    unsafe {
        if !IsWindowVisible(h).as_bool() {
            return false;
        }
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
        if ex & WS_EX_TOOLWINDOW.0 != 0 && ex & WS_EX_APPWINDOW.0 == 0 {
            return false;
        }
        let mut pelerin = 0u32;
        if DwmGetWindowAttribute(h, DWMWA_CLOAKED, (&raw mut pelerin).cast(), 4).is_ok() && pelerin != 0 {
            return false;
        }
    }
    !matches!(sinif(h).as_str(), "Progman" | "WorkerW")
}

fn onde_bekle(h: HWND, sure: Duration) -> bool {
    let son = Instant::now() + sure;
    loop {
        if unsafe { GetForegroundWindow() } == h {
            return true;
        }
        if Instant::now() >= son {
            return false;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Pencereyi one getirir ve gercekten onde oldugunu dogrular. Sahte tus basimi kullanmaz.
fn one_getir(w: &WindowInfo) -> Result<()> {
    let h = hwnd(w.hwnd);
    kimlik_denetle((w.pid, w.start_time), bilgi(w.hwnd).as_ref())?;
    unsafe {
        if !IsWindowVisible(h).as_bool() {
            return Err(Error::Stale("pencere gizlenmis".into()));
        }
        if IsIconic(h).as_bool() {
            let _ = ShowWindowAsync(h, SW_RESTORE);
            let son = Instant::now() + Duration::from_millis(600);
            while IsIconic(h).as_bool() && Instant::now() < son {
                std::thread::sleep(Duration::from_millis(10));
            }
            if IsIconic(h).as_bool() {
                return Err(Error::Os("pencere simge durumundan cikmadi".into()));
            }
        }
        let _ = SetForegroundWindow(h);
        if !onde_bekle(h, Duration::from_millis(150)) {
            // Windows arka plan surecini reddetti: ondeki pencerenin girdi kuyruguna gecici katil.
            let on = GetForegroundWindow();
            let (ben, o) = (GetCurrentThreadId(), GetWindowThreadProcessId(on, None));
            if !on.is_invalid() && !IsHungAppWindow(on).as_bool() && !IsHungAppWindow(h).as_bool() {
                let bagli = o != 0 && o != ben && AttachThreadInput(ben, o, true).as_bool();
                let _ = BringWindowToTop(h);
                let _ = SetForegroundWindow(h);
                if bagli {
                    let _ = AttachThreadInput(ben, o, false);
                }
            }
            onde_bekle(h, Duration::from_millis(250));
        }
        // Bir an one gelip geri dusen pencere basari sayilmaz.
        std::thread::sleep(Duration::from_millis(40));
        let on = GetForegroundWindow();
        if on == h {
            return Ok(());
        }
        if !on.is_invalid() && GetAncestor(on, GA_ROOTOWNER) == h {
            return Err(Error::Stale("pencerenin onunde kendi iletisim kutusu acik".into()));
        }
    }
    Err(Error::Os("Windows pencereyi one getirmeye izin vermedi".into()))
}

/// Ust pencereler, one getirme ve uygulama/adres acma.
pub struct WinDesktop {
    /// Asili pencere ya da kabuk uzantisi cagirani bekletmesin.
    pub(crate) havuz: Havuz<()>,
}
impl Default for WinDesktop {
    fn default() -> Self {
        Self::new()
    }
}
impl WinDesktop {
    pub fn new() -> Self {
        Self { havuz: Havuz::new(|| Ok(())) }
    }
}

impl Desktop for WinDesktop {
    fn windows(&self) -> Result<Vec<WindowInfo>> {
        pencereler()
    }
    fn foreground(&self) -> Result<Option<WindowInfo>> {
        Ok(on_pencere())
    }
    fn refresh(&self, w: &WindowInfo) -> Result<WindowInfo> {
        let canli = bilgi(w.hwnd);
        kimlik_denetle((w.pid, w.start_time), canli.as_ref())?;
        canli
            .filter(|_| unsafe { IsWindowVisible(hwnd(w.hwnd)) }.as_bool())
            .ok_or_else(|| Error::Stale("pencere gizlenmis".into()))
    }
    fn focus(&self, w: &WindowInfo) -> Result<()> {
        let w = w.clone();
        self.havuz.calistir(Duration::from_secs(3), move |_, _| one_getir(&w))
    }
    fn open_app(&self, name: &str) -> Result<()> {
        crate::ac::uygulama(self, name)
    }
    fn open_url(&self, url: &str) -> Result<()> {
        crate::ac::adres(self, url)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exe_kucuk_harf() {
        assert_eq!(exe_adi(r"C:\Windows\System32\NOTEPAD.EXE"), "notepad.exe");
        assert_eq!(exe_adi(""), "");
    }

    #[test]
    fn icerik_siniflari() {
        assert!(web_sinifi("Chrome_WidgetWin_0") && web_sinifi("Chrome_RenderWidgetHostHWND"));
        assert!(!web_sinifi("Windows.UI.Core.CoreWindow") && ic_sinif("Windows.UI.Core.CoreWindow"));
        for s in ["Button", "ApplicationFrameInputSinkWindow", "Intermediate D3D Window", ""] {
            assert!(!web_sinifi(s) && !ic_sinif(s), "{s}");
        }
        assert!(!ic_sinif("Chrome_WidgetWin_0"));
        assert_eq!(icerik_pencereleri(0x7fff_fff0), (vec![], vec![]), "olmayan pencere");
    }

    #[test]
    fn kendi_surecimiz() {
        let s = surec(std::process::id());
        assert!(s.baslangic != 0 && s.exe.ends_with(".exe"));
        let yok = surec(u32::MAX - 3);
        assert!(yok.baslangic == 0 && yok.yuksek && yok.exe.is_empty());
    }

    #[test]
    fn liste_kurallari() {
        for w in pencereler().unwrap() {
            assert!(w.pid != std::process::id() && !w.title.trim().is_empty());
            assert!(w.exe == w.exe.to_lowercase());
            let canli = pid(hwnd(w.hwnd));
            assert!(canli == w.pid || canli == 0); // 0: arada kapandi
        }
    }

    #[test]
    fn yeniden_kullanilan_kimlik_yakalanir() {
        let w = WindowInfo {
            hwnd: 1,
            pid: 5,
            start_time: 9,
            exe: "a.exe".into(),
            title: "t".into(),
            rect: Rect::default(),
            foreground: false,
            elevated: false,
        };
        assert_eq!(kimlik_denetle((5, 9), Some(&w)), Ok(()));
        assert!(matches!(kimlik_denetle((5, 8), Some(&w)), Err(Error::Stale(_))));
        assert!(matches!(kimlik_denetle((6, 9), Some(&w)), Err(Error::Stale(_))));
        assert!(matches!(kimlik_denetle((5, 9), None), Err(Error::Stale(_))));
        let w = WindowInfo { start_time: 0, ..w };
        assert!(matches!(kimlik_denetle((5, 0), Some(&w)), Err(Error::Blocked(_))));
        assert!(matches!(WinDesktop::new().refresh(&w), Err(Error::Stale(_))));
    }
}
