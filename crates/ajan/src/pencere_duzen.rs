//! Pencere yaslama, buyutme, tasima ve yan yana dizme: modele gitmeden, Win32 ile.
//!
//! `coz` yalniz cumleyi anlar, yerlesim hesabi saf fonksiyonlardadir, pencereye yalniz
//! `uygula` dokunur. Pencere kapatma bilerek yoktur.
#![cfg_attr(not(windows), allow(dead_code))]

use crate::aninda::{ad_mi, fiil_ayir, sadelestir, takma_adlar, Hal};
use guvenlik::fold;
use ortak::Rect;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Yon {
    Sol,
    Sag,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Hedef {
    /// Ajan'a ait olmayan en ustteki pencere.
    On,
    Uygulama(&'static Uygulama),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ekran {
    /// 1: ana ekran; gerisi soldan saga.
    Sira(usize),
    Diger,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PencereIsi {
    /// En cok iki pencere, farkli yonlere.
    Yasla(Vec<(Hedef, Yon)>),
    Buyut(Hedef),
    Kucult(Hedef),
    GeriGetir(Hedef),
    Tasi(Hedef, Ekran),
    YanYana,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Uygulama {
    pub(crate) ad: &'static str,
    /// `aninda` listesindekilere ek yazimlar.
    adlar: &'static [&'static str],
    exe: &'static [&'static str],
}

const fn uyg(ad: &'static str, adlar: &'static [&'static str], exe: &'static [&'static str]) -> Uygulama {
    Uygulama { ad, adlar, exe }
}

static UYGULAMALAR: &[Uygulama] = &[
    uyg("Chrome", &[], &["chrome.exe"]),
    uyg("Edge", &[], &["msedge.exe"]),
    uyg("Opera", &[], &["opera.exe"]),
    uyg("Firefox", &["firefox"], &["firefox.exe"]),
    uyg("VS Code", &[], &["code.exe"]),
    uyg("Visual Studio", &["visual studio"], &["devenv.exe"]),
    uyg("WhatsApp", &[], &["whatsapp.exe", "whatsapp.root.exe"]),
    uyg("Spotify", &[], &["spotify.exe"]),
    uyg("Discord", &[], &["discord.exe"]),
    uyg("Steam", &[], &["steamwebhelper.exe", "steam.exe"]),
    uyg("Claude", &[], &["claude.exe"]),
    uyg("Antigravity", &[], &["antigravity.exe"]),
    uyg("Not Defteri", &[], &["notepad.exe"]),
    uyg("Hesap Makinesi", &[], &["calculatorapp.exe", "calculator.exe"]),
    uyg("Dosya Gezgini", &["dosya gezgini"], &["explorer.exe"]),
    uyg("Ayarlar", &["ayarlar"], &["systemsettings.exe"]),
    uyg("Terminal", &["terminal", "windows terminal"], &["windowsterminal.exe"]),
    uyg("Word", &["word"], &["winword.exe"]),
    uyg("Excel", &["excel"], &["excel.exe"]),
    uyg("PowerPoint", &["powerpoint"], &["powerpnt.exe"]),
    uyg("SolidWorks", &[], &["sldworks.exe"]),
    uyg("Obsidian", &[], &["obsidian.exe"]),
    uyg("CodeBlocks", &[], &["codeblocks.exe"]),
    uyg("Riot Client", &[], &["riot client.exe", "riotclientux.exe", "leagueclientux.exe"]),
];

/// Uygulamanin program dosyalari; tablo disindakiler icin bos.
pub(crate) fn exeler(ad: &str) -> &'static [&'static str] {
    UYGULAMALAR.iter().find(|u| u.ad == ad).map_or(&[], |u| u.exe)
}

const YASLA: &[&str] = &["yasla", "yaslasana", "yaslar misin", "yaslayabilir misin"];

/// "chrome'u", "bu pencereyi", "chrome penceresini"
fn hedef_coz(s: &str) -> Option<Hedef> {
    if matches!(s, "pencereyi" | "bu pencereyi" | "su pencereyi" | "ondeki pencereyi" | "aktif pencereyi") {
        return Some(Hedef::On);
    }
    let ad = s.strip_suffix(" penceresini").unwrap_or(s);
    UYGULAMALAR
        .iter()
        .find(|u| u.adlar.iter().chain(takma_adlar(u.ad)).any(|a| ad_mi(ad, a, Hal::Belirtme)))
        .map(Hedef::Uygulama)
}

/// "chrome'u sola" -> (Chrome, Sol)
fn yonlu(s: &str) -> Option<(Hedef, Yon)> {
    let (hedef, yon) = fiil_ayir(s, &["sola", "sol tarafa"])
        .map(|h| (h, Yon::Sol))
        .or_else(|| fiil_ayir(s, &["saga", "sag tarafa"]).map(|h| (h, Yon::Sag)))?;
    Some((hedef_coz(hedef)?, yon))
}

/// "X'i sola yasla" ya da "X'i sola, Y'yi saga yasla". Yalniz son parcada fiil sarttir.
fn yasla_coz(metin: &str) -> Option<PencereIsi> {
    let virgullu = fold(metin).replace(',', " ve ");
    let parcalar: Vec<String> = virgullu
        .split(" ve ")
        // "Ajan, Chrome'u sola yasla": bastaki seslenis is degildir.
        .skip_while(|p| p.chars().count() < 20 && sadelestir(p).is_none())
        .filter(|p| !p.trim().is_empty())
        .map(sadelestir)
        .collect::<Option<_>>()?;
    let (son, bas) = parcalar.split_last()?;
    let son = yonlu(fiil_ayir(son, YASLA)?)?;
    let mut v = Vec::new();
    for p in bas {
        v.push(yonlu(fiil_ayir(p, YASLA).unwrap_or(p))?);
    }
    v.push(son);
    match v[..] {
        [_] => {}
        [(a, y), (b, z)] if a != b && y != z => {}
        _ => return None,
    }
    Some(PencereIsi::Yasla(v))
}

fn ekran_coz(s: &str) -> Option<Ekran> {
    let sira = s.strip_suffix(" ekrana").or_else(|| s.strip_suffix(" monitore"))?;
    Some(match sira {
        "ana" | "birinci" | "1" => Ekran::Sira(1),
        "ikinci" | "2" => Ekran::Sira(2),
        "ucuncu" | "3" => Ekran::Sira(3),
        "diger" | "obur" | "oteki" => Ekran::Diger,
        _ => return None,
    })
}

fn tasi_coz(s: &str) -> Option<PencereIsi> {
    let s = fiil_ayir(s, &["tasi", "tasisana", "tasir misin", "tasiyabilir misin"])?;
    if let Some(e) = ekran_coz(s) {
        return Some(PencereIsi::Tasi(Hedef::On, e));
    }
    // Son iki sozcuk ekrandir: "chrome'u | diger ekrana".
    let (i, _) = s.rmatch_indices(' ').nth(1)?;
    Some(PencereIsi::Tasi(hedef_coz(&s[..i])?, ekran_coz(&s[i + 1..])?))
}

/// Cumle tek bir pencere isi anlatiyorsa. Taninmayan uygulama adi `None` doner.
pub(crate) fn coz(metin: &str) -> Option<PencereIsi> {
    let s = sadelestir(metin)?;
    if let Some(p) = yasla_coz(metin).or_else(|| tasi_coz(&s)) {
        return Some(p);
    }
    if let Some(h) = fiil_ayir(&s, &["yan yana diz", "yan yana dizsene", "yan yana dizer misin"]) {
        let hepsi = ["pencereleri", "acik pencereleri", "tum pencereleri", "butun pencereleri"];
        return hepsi.contains(&h).then_some(PencereIsi::YanYana);
    }
    const TAM: &[&str] = &["tam ekran yap", "tam ekran yapsana", "tam ekran yapar misin"];
    type Kur = fn(Hedef) -> PencereIsi;
    let isler: [(&[&str], Kur); 4] = [
        (TAM, PencereIsi::Buyut),
        (&["buyut", "buyutsene", "buyutur musun"], PencereIsi::Buyut),
        (&["simge durumuna kucult", "kucult", "kucultsene", "kucultur musun"], PencereIsi::Kucult),
        (&["geri getir", "geri getirsene", "geri getirir misin", "eski haline getir"], PencereIsi::GeriGetir),
    ];
    isler.iter().find_map(|(fiil, kur)| Some(kur(hedef_coz(fiil_ayir(&s, fiil)?)?)))
}

// --- Yerlesim hesabi (fiziksel piksel) ---

fn yarim(alan: Rect, yon: Yon) -> Rect {
    let sol = alan.w / 2;
    match yon {
        Yon::Sol => Rect { w: sol, ..alan },
        Yon::Sag => Rect { x: alan.x + sol, w: alan.w - sol, ..alan },
    }
}

/// 2 ve 3 pencere sutun, 4 pencere ikiye iki.
fn dizilim(alan: Rect, n: usize) -> Vec<Rect> {
    if n == 4 {
        let ust = alan.h / 2;
        return [(alan.y, ust), (alan.y + ust, alan.h - ust)]
            .into_iter()
            .flat_map(|(y, h)| [Yon::Sol, Yon::Sag].map(|yon| Rect { y, h, ..yarim(alan, yon) }))
            .collect();
    }
    let kenar = |i: usize| alan.x + (alan.w as i64 * i as i64 / n as i64) as i32;
    (0..n).map(|i| Rect { x: kenar(i), w: kenar(i + 1) - kenar(i), ..alan }).collect()
}

/// Gorunen cercevesi `hedef` olacak pencere dikdortgeni. `dis`: GetWindowRect, `ic`: DWM cercevesi.
fn kenarlikli(hedef: Rect, dis: Rect, ic: Rect) -> Rect {
    // Animasyon ortasinda okunan sacma deger kenarlik sayilmaz.
    let k = |v: i32| if (0..=64).contains(&v) { v } else { 0 };
    let (sol, ust) = (k(ic.x - dis.x), k(ic.y - dis.y));
    let (sag, alt) = (k(dis.x + dis.w - ic.x - ic.w), k(dis.y + dis.h - ic.y - ic.h));
    Rect { x: hedef.x - sol, y: hedef.y - ust, w: hedef.w + sol + sag, h: hedef.h + ust + alt }
}

/// Alandan tasmayacak bicimde kaydirir; sigmiyorsa sol ust kose gorunur kalir.
fn iceri_al(r: Rect, alan: Rect) -> Rect {
    let kaydir = |v: i32, boy: i32, a: i32, b: i32| v.min(a + b - boy).max(a);
    Rect { x: kaydir(r.x, r.w, alan.x, alan.w), y: kaydir(r.y, r.h, alan.y, alan.h), ..r }
}

/// Boyutu degismeyen pencere yerinin ortasina konur.
fn ortala(ic: Rect, yer: Rect, alan: Rect) -> Rect {
    let r = Rect { x: yer.x + (yer.w - ic.w) / 2, y: yer.y + (yer.h - ic.h) / 2, ..ic };
    iceri_al(r, alan)
}

/// Pencerenin baska ekrandaki karsiligi: yeri ve boyutu ekrana oranla korunur.
fn aktar(ic: Rect, kaynak: Rect, hedef: Rect, boyutlanir: bool) -> Rect {
    let oran = |v: i32, a: i32, b: i32| (v as i64 * b as i64 / a.max(1) as i64) as i32;
    let (w, h) = if boyutlanir {
        (oran(ic.w, kaynak.w, hedef.w).min(hedef.w), oran(ic.h, kaynak.h, hedef.h).min(hedef.h))
    } else {
        (ic.w, ic.h)
    };
    let x = hedef.x + oran(ic.x - kaynak.x, kaynak.w, hedef.w);
    let y = hedef.y + oran(ic.y - kaynak.y, kaynak.h, hedef.h);
    iceri_al(Rect { x, y, w, h }, hedef)
}

/// Gidilecek ekranin sirasi; `n` ekrandan `simdiki` uzerindeyiz.
fn ekran_sec(istek: Ekran, simdiki: usize, n: usize) -> Option<usize> {
    match istek {
        Ekran::Sira(s) => (1..=n).contains(&s).then(|| s - 1),
        Ekran::Diger => (n > 1).then(|| (simdiki + 1) % n),
    }
}

#[cfg(windows)]
pub(crate) fn baslik_cubuklu(h: isize) -> bool {
    use windows::Win32::{Foundation::HWND, UI::WindowsAndMessaging::{GetWindowLongPtrW, GWL_STYLE, WS_CAPTION}};
    unsafe { GetWindowLongPtrW(HWND(h as *mut _), GWL_STYLE) as u32 & WS_CAPTION.0 == WS_CAPTION.0 }
}

#[cfg(not(windows))]
pub(crate) fn baslik_cubuklu(_h: isize) -> bool {
    false
}

/// Isi uygular ve kisa Turkce sonuc dondurur.
#[cfg(windows)]
pub(crate) fn uygula(is: &PencereIsi) -> Option<String> {
    Some(win::uygula(is).unwrap_or_else(|e| e))
}

/// Pencere duzeni yalniz Windows'ta var; istek modele kalir.
#[cfg(not(windows))]
pub(crate) fn uygula(_is: &PencereIsi) -> Option<String> {
    None
}

#[cfg(windows)]
mod win {
    use super::*;
    use ogeler::WinDesktop;
    use ortak::{Desktop, WindowInfo};
    use std::ffi::c_void;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};
    use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, RECT};
    use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    use windows::Win32::UI::WindowsAndMessaging::*;

    type Sonuc<T> = Result<T, String>;

    #[repr(C)]
    struct EkranBilgi {
        boy: u32,
        tam: RECT,
        calisma: RECT,
        bayrak: u32,
    }

    type EkranGeri = unsafe extern "system" fn(isize, isize, *mut RECT, isize) -> i32;

    #[link(name = "user32")]
    extern "system" {
        fn SetThreadDpiAwarenessContext(c: isize) -> isize;
        fn EnumDisplayMonitors(hdc: isize, kirp: *const RECT, f: EkranGeri, veri: isize) -> i32;
        fn GetMonitorInfoW(ekran: isize, bilgi: *mut EkranBilgi) -> i32;
        fn MonitorFromWindow(h: *mut c_void, bayrak: u32) -> isize;
    }

    /// Bu parcacikta koordinatlar fiziksel piksel olsun; birakilinca eski haline doner.
    struct Fiziksel(isize);
    impl Fiziksel {
        fn new() -> Self {
            // DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2
            Self(unsafe { SetThreadDpiAwarenessContext(-4) })
        }
    }
    impl Drop for Fiziksel {
        fn drop(&mut self) {
            if self.0 != 0 {
                unsafe { SetThreadDpiAwarenessContext(self.0) };
            }
        }
    }

    struct Monitor {
        no: isize,
        ana: bool,
        /// Gorev cubugu haric.
        alan: Rect,
    }

    fn rect(r: RECT) -> Rect {
        Rect { x: r.left, y: r.top, w: r.right - r.left, h: r.bottom - r.top }
    }

    unsafe extern "system" fn topla(m: isize, _dc: isize, _r: *mut RECT, v: isize) -> i32 {
        (*(v as *mut Vec<isize>)).push(m);
        1
    }

    /// Ana ekran basta, gerisi soldan saga.
    fn ekranlar() -> Vec<Monitor> {
        let mut nolar: Vec<isize> = Vec::new();
        unsafe { EnumDisplayMonitors(0, std::ptr::null(), topla, &raw mut nolar as isize) };
        let mut v: Vec<Monitor> = nolar
            .into_iter()
            .filter_map(|no| {
                let mut b: EkranBilgi = unsafe { std::mem::zeroed() };
                b.boy = size_of::<EkranBilgi>() as u32;
                // MONITORINFOF_PRIMARY = 1
                (unsafe { GetMonitorInfoW(no, &mut b) } != 0).then(|| Monitor {
                    no,
                    ana: b.bayrak & 1 != 0,
                    alan: rect(b.calisma),
                })
            })
            .collect();
        v.sort_by_key(|m| (!m.ana, m.alan.x, m.alan.y));
        v
    }

    fn hwnd(w: &WindowInfo) -> HWND {
        HWND(w.hwnd as *mut c_void)
    }

    fn ekrani(w: &WindowInfo) -> isize {
        // MONITOR_DEFAULTTONEAREST = 2
        unsafe { MonitorFromWindow(hwnd(w).0, 2) }
    }

    fn alani(w: &WindowInfo) -> Sonuc<Rect> {
        let no = ekrani(w);
        ekranlar().iter().find(|m| m.no == no).map(|m| m.alan).ok_or_else(|| "Ekran bilgisi okunamadı.".into())
    }

    fn simgede(w: &WindowInfo) -> bool {
        unsafe { IsIconic(hwnd(w)) }.as_bool()
    }

    fn buyuk(w: &WindowInfo) -> bool {
        unsafe { IsZoomed(hwnd(w)) }.as_bool()
    }

    fn bicim(w: &WindowInfo) -> u32 {
        unsafe { GetWindowLongPtrW(hwnd(w), GWL_STYLE) as u32 }
    }

    fn boyutlanir(w: &WindowInfo) -> bool {
        bicim(w) & WS_THICKFRAME.0 != 0
    }

    /// `ogeler` gizli, pelerinli, arac, basliksiz ve kendi pencerelerimizi zaten eler;
    /// burada kabuk parcalari, ustte duran katmanlar ve iletisim kutulari da elenir.
    fn uygun(w: &WindowInfo) -> bool {
        let h = hwnd(w);
        let mut buf = [0u16; 128];
        let n = unsafe { GetClassNameW(h, &mut buf) }.max(0) as usize;
        let sinif = String::from_utf16_lossy(&buf[..n]);
        let kabuk = [
            "Shell_TrayWnd", "Shell_SecondaryTrayWnd", "Progman", "WorkerW", "Windows.UI.Core.CoreWindow",
            "XamlExplorerHostIslandWindow",
        ];
        if w.exe == "ajan.exe" || sinif.starts_with("Ajan.") || kabuk.contains(&sinif.as_str()) {
            return false;
        }
        unsafe {
            let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
            if ex & WS_EX_TRANSPARENT.0 != 0 {
                return false;
            }
            if ex & WS_EX_APPWINDOW.0 != 0 {
                return true;
            }
            let sahipli = GetWindow(h, GW_OWNER).is_ok_and(|s| IsWindowVisible(s).as_bool());
            ex & WS_EX_NOACTIVATE.0 == 0 && !sahipli
        }
    }

    /// En ustten alta.
    fn pencereler(d: &WinDesktop) -> Sonuc<Vec<WindowInfo>> {
        let v = d.windows().map_err(|e| e.to_string())?;
        Ok(v.into_iter().filter(uygun).collect())
    }

    fn adi(h: Hedef) -> &'static str {
        match h {
            Hedef::On => "Pencere",
            Hedef::Uygulama(u) => u.ad,
        }
    }

    /// Uygulamada once gorunen pencere; hepsi simgedeyse en ustteki.
    fn bul(hepsi: &[WindowInfo], h: Hedef) -> Sonuc<WindowInfo> {
        if matches!(h, Hedef::On) {
            // Hep ustte duran kucuk pencere (resim icinde resim) listenin basindadir ama kullanilan o degildir.
            let ustte = |w: &WindowInfo| unsafe { GetWindowLongPtrW(hwnd(w), GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0 };
            let acik = || hepsi.iter().filter(|w| !simgede(w));
            if let Some(w) = acik().find(|w| w.foreground).or_else(|| acik().find(|w| !ustte(w))) {
                return Ok(w.clone());
            }
        }
        let mut aday = hepsi.iter().filter(|w| match h {
            Hedef::On => !simgede(w),
            Hedef::Uygulama(u) => u.exe.contains(&w.exe.as_str()),
        });
        let ilk = aday.next().cloned();
        let secilen = match &ilk {
            Some(w) if simgede(w) => aday.find(|w| !simgede(w)).cloned().or(ilk),
            _ => ilk,
        };
        secilen.ok_or_else(|| match h {
            Hedef::On => "Düzenlenecek açık pencere yok.".into(),
            Hedef::Uygulama(u) => format!("Açık {} penceresi bulamadım.", u.ad),
        })
    }

    fn yetkiliyim() -> bool {
        unsafe {
            let mut jeton = HANDLE::default();
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut jeton).is_err() {
                return false;
            }
            let mut e = TOKEN_ELEVATION::default();
            let boy = size_of::<TOKEN_ELEVATION>() as u32;
            let ok = GetTokenInformation(jeton, TokenElevation, Some((&raw mut e).cast()), boy, &mut 0).is_ok();
            let _ = CloseHandle(jeton);
            ok && e.TokenIsElevated != 0
        }
    }

    /// Takili ya da bizden yetkili pencereye hic dokunma.
    fn denetle(w: &WindowInfo, ad: &str) -> Sonuc<()> {
        if unsafe { IsHungAppWindow(hwnd(w)) }.as_bool() {
            return Err(format!("{ad} yanıt vermiyor."));
        }
        if w.elevated && !yetkiliyim() {
            return Err(format!("{ad} yönetici yetkisiyle çalışıyor, düzenleyemem."));
        }
        Ok(())
    }

    fn goster(w: &WindowInfo, nasil: SHOW_WINDOW_CMD) {
        // Es zamansiz: hedefin ileti kuyrugu beklenmez.
        let _ = unsafe { ShowWindowAsync(hwnd(w), nasil) };
    }

    fn bekle(sure: u64, f: impl Fn() -> bool) -> bool {
        let son = Instant::now() + Duration::from_millis(sure);
        while !f() {
            if Instant::now() >= son {
                return false;
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        true
    }

    /// Buyutulmus ya da simgedeki pencereyi normal boyuta dondurur.
    fn normale(w: &WindowInfo, ad: &str) -> Sonuc<()> {
        let normal = || !simgede(w) && !buyuk(w);
        if normal() {
            return Ok(());
        }
        goster(w, SW_SHOWNORMAL);
        if !bekle(600, normal) {
            return Err(format!("{ad} normal boyuta dönmedi."));
        }
        // Cerceve olculmeden once yerine otursun.
        std::thread::sleep(Duration::from_millis(60));
        Ok(())
    }

    fn cerceve(d: &WinDesktop, w: &WindowInfo) -> Option<Rect> {
        d.refresh(w).ok().map(|w| w.rect)
    }

    fn yerlestir(w: &WindowInfo, r: Rect, boyutla: bool) -> bool {
        let mut b = SWP_ASYNCWINDOWPOS | SWP_NOACTIVATE | SWP_NOOWNERZORDER;
        if !boyutla {
            b |= SWP_NOSIZE;
        }
        unsafe { SetWindowPos(hwnd(w), HWND_TOP, r.x, r.y, r.w, r.h, b) }.is_ok()
    }

    /// Gorunen cerceveyi `yer`e oturtur. Pencere once normal boyutta olmali.
    fn koy(d: &WinDesktop, w: &WindowInfo, ad: &str, yer: Rect, alan: Rect) -> Sonuc<()> {
        let olmadi = || format!("{ad} yerleştirilemedi.");
        let olc = || -> Sonuc<(Rect, Rect)> {
            let mut dis = RECT::default();
            unsafe { GetWindowRect(hwnd(w), &mut dis) }.map_err(|_| olmadi())?;
            Ok((rect(dis), cerceve(d, w).ok_or_else(olmadi)?))
        };
        let (dis, ic) = olc()?;
        let boyutla = boyutlanir(w);
        let yer = if boyutla { yer } else { ortala(ic, yer, alan) };
        if !yerlestir(w, kenarlikli(yer, dis, ic), boyutla) {
            return Err(olmadi());
        }
        let yakin = |a: i32, b: i32| (a - b).abs() <= 8;
        let yerinde = || cerceve(d, w).is_some_and(|c| yakin(c.x, yer.x) && yakin(c.y, yer.y));
        if !bekle(600, yerinde) {
            return Err(olmadi());
        }
        // En kucuk boyutu yarim ekrandan genis uygulama ekrandan tasmasin.
        let (dis, ic) = olc()?;
        let iceride = iceri_al(ic, alan);
        if boyutla && (ic.w > yer.w + 8 || ic.h > yer.h + 8) && iceride != ic {
            yerlestir(w, kenarlikli(iceride, dis, ic), false);
        }
        Ok(())
    }

    fn yasla(d: &WinDesktop, isler: &[(Hedef, Yon)]) -> Sonuc<String> {
        let hepsi = pencereler(d)?;
        let (mut olan, mut hata) = (Vec::new(), Vec::new());
        for &(h, yon) in isler {
            let ad = adi(h);
            let r = bul(&hepsi, h).and_then(|w| {
                denetle(&w, ad)?;
                normale(&w, ad)?;
                let alan = alani(&w)?;
                koy(d, &w, ad, yarim(alan, yon), alan)
            });
            match r {
                Ok(()) => olan.push(format!("{ad} {}", if yon == Yon::Sol { "sola" } else { "sağa" })),
                Err(e) => hata.push(e),
            }
        }
        if !olan.is_empty() {
            hata.insert(0, format!("{} yaslandı.", olan.join(", ")));
        }
        Ok(hata.join(" "))
    }

    fn tasi(d: &WinDesktop, h: Hedef, istek: Ekran) -> Sonuc<String> {
        let ad = adi(h);
        let w = bul(&pencereler(d)?, h)?;
        denetle(&w, ad)?;
        let ekranlar = ekranlar();
        let yeri = |w: &WindowInfo| {
            let no = ekrani(w);
            ekranlar.iter().position(|m| m.no == no).unwrap_or(0)
        };
        let ilk = yeri(&w);
        let Some(yeni) = ekran_sec(istek, ilk, ekranlar.len()) else {
            return Err(if ekranlar.len() < 2 { "Başka ekran bağlı değil." } else { "O sırada ekran yok." }.into());
        };
        if yeni == ilk {
            return Ok(format!("{ad} zaten o ekranda."));
        }
        let buyuktu = buyuk(&w);
        normale(&w, ad)?;
        let simdi = yeri(&w);
        let hedef = ekranlar[yeni].alan;
        let ic = cerceve(d, &w).ok_or_else(|| format!("{ad} taşınamadı."))?;
        let r = aktar(ic, ekranlar[simdi].alan, hedef, boyutlanir(&w));
        // Once yalniz yer: uygulama yeni ekranin DPI'ina gore kendini boyutlasin, sonra son boyut.
        // Yeni ekrandan genis pencere kosesinden konur; yoksa cogunlugu eski ekranda kalir ve tasinmamis sayilir.
        let ilk_yer = if ic.w > hedef.w || ic.h > hedef.h { Rect { x: hedef.x, y: hedef.y, ..r } } else { r };
        if !yerlestir(&w, ilk_yer, false) || !bekle(600, || yeri(&w) == yeni) {
            return Err(format!("{ad} taşınamadı."));
        }
        std::thread::sleep(Duration::from_millis(80));
        koy(d, &w, ad, r, hedef)?;
        if buyuktu {
            goster(&w, SW_MAXIMIZE);
        }
        Ok(format!("{ad} taşındı."))
    }

    fn yan_yana(d: &WinDesktop) -> Sonuc<String> {
        let mut v: Vec<WindowInfo> = pencereler(d)?
            .into_iter()
            .filter(|w| !simgede(w) && boyutlanir(w) && denetle(w, "").is_ok())
            .collect();
        // Dizilim tek ekrandadir: en ustteki pencerenin ekrani.
        if let Some(e) = v.first().map(ekrani) {
            v.retain(|w| ekrani(w) == e);
        }
        v.truncate(4);
        if v.len() < 2 {
            return Err("Yan yana dizmek için bu ekranda en az iki açık pencere gerekli.".into());
        }
        let alan = alani(&v[0])?;
        let olan = v
            .iter()
            .zip(dizilim(alan, v.len()))
            .filter(|(w, yer)| normale(w, "").and_then(|_| koy(d, w, "", *yer, alan)).is_ok())
            .count();
        match olan {
            0 => Err("Pencereler dizilemedi.".into()),
            n if n == v.len() => Ok(format!("{n} pencere yan yana dizildi.")),
            n => Ok(format!("{} pencereden {n} tanesi dizildi.", v.len())),
        }
    }

    /// Bizim simgeye indirdigimiz son pencere: "geri getir" once onu arar.
    static SON_KUCULEN: Mutex<Option<(isize, u32)>> = Mutex::new(None);

    fn son_kuculen(hepsi: &[WindowInfo]) -> Option<WindowInfo> {
        let son = *SON_KUCULEN.lock().unwrap_or_else(|e| e.into_inner());
        hepsi.iter().find(|w| Some((w.hwnd, w.pid)) == son && simgede(w)).cloned()
    }

    fn geri_getir(d: &WinDesktop, h: Hedef) -> Sonuc<String> {
        let hepsi = pencereler(d)?;
        let w = match h {
            Hedef::On => son_kuculen(&hepsi)
                .or_else(|| hepsi.iter().find(|w| !simgede(w)).filter(|w| buyuk(w)).cloned())
                // Simgeye inen pencere siranin sonuna gider.
                .or_else(|| hepsi.iter().rfind(|w| simgede(w)).cloned())
                .ok_or("Geri getirilecek pencere yok.")?,
            Hedef::Uygulama(u) => {
                let onun = |w: &&WindowInfo| u.exe.contains(&w.exe.as_str());
                son_kuculen(&hepsi)
                    .filter(|w| onun(&w))
                    .or_else(|| hepsi.iter().filter(onun).find(|w| simgede(w)).cloned())
                    .map_or_else(|| bul(&hepsi, h), Ok)?
            }
        };
        denetle(&w, adi(h))?;
        goster(&w, SW_RESTORE);
        Ok(format!("{} geri getirildi.", adi(h)))
    }

    pub(super) fn uygula(is: &PencereIsi) -> Sonuc<String> {
        let _f = Fiziksel::new();
        let d = WinDesktop::new();
        match is {
            PencereIsi::Yasla(v) => yasla(&d, v),
            PencereIsi::Tasi(h, e) => tasi(&d, *h, *e),
            PencereIsi::YanYana => yan_yana(&d),
            PencereIsi::GeriGetir(h) => geri_getir(&d, *h),
            PencereIsi::Buyut(h) => {
                let w = bul(&pencereler(&d)?, *h)?;
                denetle(&w, adi(*h))?;
                if !boyutlanir(&w) && bicim(&w) & WS_MAXIMIZEBOX.0 == 0 {
                    return Err(format!("{} büyütülemiyor.", adi(*h)));
                }
                goster(&w, SW_MAXIMIZE);
                Ok(format!("{} büyütüldü.", adi(*h)))
            }
            PencereIsi::Kucult(h) => {
                let w = bul(&pencereler(&d)?, *h)?;
                denetle(&w, adi(*h))?;
                goster(&w, SW_MINIMIZE);
                *SON_KUCULEN.lock().unwrap_or_else(|e| e.into_inner()) = Some((w.hwnd, w.pid));
                Ok(format!("{} küçültüldü.", adi(*h)))
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// Yalniz okur: hicbir pencereye dokunmaz.
        #[test]
        fn ekranlar_ve_adaylar_okunur() {
            let _f = Fiziksel::new();
            let e = ekranlar();
            assert!(e.iter().all(|m| m.alan.w > 0 && m.alan.h > 0));
            assert!(e.iter().skip(1).all(|m| !m.ana));
            for w in pencereler(&WinDesktop::new()).unwrap() {
                assert!(w.exe != "ajan.exe" && w.pid != std::process::id());
            }
        }

        #[test]
        fn acik_olmayan_uygulama_ileti_verir() {
            let u = &UYGULAMALAR[0];
            assert_eq!(bul(&[], Hedef::Uygulama(u)).unwrap_err(), "Açık Chrome penceresi bulamadım.");
            assert_eq!(bul(&[], Hedef::On).unwrap_err(), "Düzenlenecek açık pencere yok.");
        }

        #[test]
        fn ondeki_pencere_listede_ilk_olmasa_da_secilir() {
            // Var olmayan tanitici: canli pencereye dokunulmaz.
            let w = |hwnd: isize, foreground: bool| WindowInfo {
                hwnd,
                pid: 1,
                start_time: 1,
                exe: "x.exe".into(),
                title: "x".into(),
                rect: Rect { x: 0, y: 0, w: 10, h: 10 },
                foreground,
                elevated: false,
            };
            assert_eq!(bul(&[w(-11, false), w(-12, true)], Hedef::On).unwrap().hwnd, -12);
            assert_eq!(bul(&[w(-11, false), w(-12, false)], Hedef::On).unwrap().hwnd, -11);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use komut::{Parsed, Parser};

    fn u(ad: &str) -> Hedef {
        Hedef::Uygulama(UYGULAMALAR.iter().find(|x| x.ad == ad).unwrap())
    }

    const TAM_HD: Rect = Rect { x: 0, y: 0, w: 1920, h: 1040 };

    #[test]
    fn yaslama_cumleleri() {
        use Yon::*;
        let y = |v: Vec<(Hedef, Yon)>| Some(PencereIsi::Yasla(v));
        for (s, b) in [
            ("Chrome'u sola yasla", y(vec![(u("Chrome"), Sol)])),
            ("VS Code'u sağa yasla.", y(vec![(u("VS Code"), Sag)])),
            ("Chrome’u sağ tarafa yaslar mısın?", y(vec![(u("Chrome"), Sag)])),
            ("lütfen vatsabı sola yaslasana", y(vec![(u("WhatsApp"), Sol)])),
            ("not defterini sola yasla", y(vec![(u("Not Defteri"), Sol)])),
            ("dosya gezginini sağa yasla", y(vec![(u("Dosya Gezgini"), Sag)])),
            ("ayarları sağa yasla", y(vec![(u("Ayarlar"), Sag)])),
            ("Opera penceresini sola yasla", y(vec![(u("Opera"), Sol)])),
            ("pencereyi sola yasla", y(vec![(Hedef::On, Sol)])),
            ("Bu pencereyi sağa yasla!", y(vec![(Hedef::On, Sag)])),
            ("Chrome'u sola, VS Code'u sağa yasla", y(vec![(u("Chrome"), Sol), (u("VS Code"), Sag)])),
            ("chrome'u sağa ve claude'u sola yasla", y(vec![(u("Chrome"), Sag), (u("Claude"), Sol)])),
            ("Ajan, Chrome'u sola yasla", y(vec![(u("Chrome"), Sol)])),
            ("Hadi, Chrome'u sola, VS Code'u sağa yasla", y(vec![(u("Chrome"), Sol), (u("VS Code"), Sag)])),
            ("Chrome'u sola yasla, VS Code'u sağa yasla.", y(vec![(u("Chrome"), Sol), (u("VS Code"), Sag)])),
        ] {
            assert_eq!(coz(s), b, "input: {s}");
        }
    }

    #[test]
    fn boyut_tasima_ve_dizme_cumleleri() {
        use PencereIsi::*;
        for (s, b) in [
            ("pencereyi tam ekran yap", Buyut(Hedef::On)),
            ("Chrome'u tam ekran yap", Buyut(u("Chrome"))),
            ("Chrome'u büyüt", Buyut(u("Chrome"))),
            ("spotify'ı küçültür müsün", Kucult(u("Spotify"))),
            ("Discord'u simge durumuna küçült", Kucult(u("Discord"))),
            ("pencereyi geri getir", GeriGetir(Hedef::On)),
            ("Chrome'u geri getir", GeriGetir(u("Chrome"))),
            ("ikinci ekrana taşı", Tasi(Hedef::On, Ekran::Sira(2))),
            ("2. ekrana taşı", Tasi(Hedef::On, Ekran::Sira(2))),
            ("pencereyi ikinci ekrana taşı", Tasi(Hedef::On, Ekran::Sira(2))),
            ("chrome'u diğer ekrana taşı", Tasi(u("Chrome"), Ekran::Diger)),
            ("VS Code'u öbür monitöre taşır mısın?", Tasi(u("VS Code"), Ekran::Diger)),
            ("pencereyi ana ekrana taşı", Tasi(Hedef::On, Ekran::Sira(1))),
            ("pencereleri yan yana diz", YanYana),
            ("Açık pencereleri yan yana dizer misin?", YanYana),
        ] {
            assert_eq!(coz(s), Some(b), "input: {s}");
            // Ayristirici tanisaydi bu yol hic calismazdi.
            assert_eq!(Parser::new().parse(s, 0), Parsed::NotInstant, "input: {s}");
        }
    }

    #[test]
    fn baska_cumleler_pencere_oynatmaz() {
        for s in [
            "",
            ",",
            "ve",
            "sola yasla",
            "metni sola yasla",
            "başlığı sağa yasla",
            "Chrome'u yasla",
            "Chrome'u sola",
            "Chrome'u sola yaslama",
            "Chrome'u sola değil sağa yasla",
            "Chrome'u sola yasla ve YouTube'u aç",
            "Chrome'u sola yasla, sonra kaydet",
            "Chrome'u sola yasla, Discord'u küçült",
            "Chrome'u sola, Discord'u sola yasla",
            "Chrome'u sola, Chrome'u sağa yasla",
            "Chrome'u sola, Discord'u sağa, Opera'yı sola yasla",
            "Chrome'u, Discord'u sağa yasla",
            "bilinmeyen'i sola yasla",
            "Chromium'u sola yasla",
            "resmi büyüt",
            "yazıyı küçült",
            // Yalin olani `hazir` yapar: gorev cubugu da kapanir.
            "tam ekran yap",
            "videoyu tam ekran yap",
            "tam ekran yapma",
            "tam ekran",
            "pencereyi kapat",
            "Chrome'u kapat",
            "Chrome'u küçültme",
            "geri getir",
            "silinen dosyayı geri getir",
            "dosyayı diğer ekrana taşı",
            "dosyayı ikinci klasöre taşı",
            "ikinci ekrana taşıma",
            "ekrana taşı",
            "taşı",
            "fotoğrafları yan yana diz",
            "pencereleri yan yana dizme",
            "yan yana diz",
        ] {
            assert_eq!(coz(s), None, "eslesmemeliydi: {s}");
        }
    }

    #[test]
    fn ayristiricinin_pencere_komutlari_ona_kalir() {
        for s in ["pencereyi büyüt", "pencereyi küçült", "ekranı kapla", "masaüstünü göster", "pencere değiştir"] {
            assert_ne!(Parser::new().parse(s, 0), Parsed::NotInstant, "input: {s}");
        }
    }

    #[test]
    fn yarim_ekranlar_alani_tam_kaplar() {
        for alan in [TAM_HD, Rect { x: -1707, y: -200, w: 1707, h: 1027 }] {
            let (l, r) = (yarim(alan, Yon::Sol), yarim(alan, Yon::Sag));
            assert_eq!((l.x, l.x + l.w, r.x + r.w), (alan.x, r.x, alan.x + alan.w));
            assert_eq!((l.y, l.h, r.y, r.h), (alan.y, alan.h, alan.y, alan.h));
        }
    }

    #[test]
    fn dizilim_ortusmez_ve_bosluk_birakmaz() {
        let alan = Rect { x: -1921, y: 31, w: 1921, h: 1049 };
        for n in 2..=4 {
            let v = dizilim(alan, n);
            assert_eq!(v.len(), n);
            let toplam: i64 = v.iter().map(|r| r.w as i64 * r.h as i64).sum();
            assert_eq!(toplam, alan.w as i64 * alan.h as i64, "{n}");
            for (i, a) in v.iter().enumerate() {
                assert_eq!(iceri_al(*a, alan), *a);
                for b in &v[i + 1..] {
                    let ayri = a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y;
                    assert!(ayri, "{a:?} {b:?}");
                }
            }
        }
    }

    #[test]
    fn gorunmez_kenarlik_eklenir() {
        let dis = Rect { x: 100, y: 100, w: 816, h: 608 };
        let ic = Rect { x: 108, y: 100, w: 800, h: 600 };
        let r = kenarlikli(yarim(TAM_HD, Yon::Sol), dis, ic);
        assert_eq!(r, Rect { x: -8, y: 0, w: 976, h: 1048 });
        // Kenarliksiz pencere ve sacma olcum hedefi bozmaz.
        assert_eq!(kenarlikli(TAM_HD, ic, ic), TAM_HD);
        assert_eq!(kenarlikli(TAM_HD, dis, Rect { x: 900, y: 900, w: 800, h: 600 }), TAM_HD);
    }

    #[test]
    fn tasan_pencere_iceri_alinir() {
        let r = |x, y, w, h| Rect { x, y, w, h };
        assert_eq!(iceri_al(r(960, 0, 1200, 1040), TAM_HD), r(720, 0, 1200, 1040));
        assert_eq!(iceri_al(r(-50, 900, 400, 300), TAM_HD), r(0, 740, 400, 300));
        assert_eq!(iceri_al(r(10, 10, 5000, 300), TAM_HD), r(0, 10, 5000, 300));
        // Boyutu sabit pencere yarimin ortasinda kalir.
        assert_eq!(ortala(r(5, 5, 400, 600), yarim(TAM_HD, Yon::Sag), TAM_HD), r(1240, 220, 400, 600));
    }

    #[test]
    fn ekranlar_arasi_oran_korunur() {
        let iki = Rect { x: 1920, y: -300, w: 2560, h: 1392 };
        assert_eq!(aktar(yarim(TAM_HD, Yon::Sag), TAM_HD, iki, true), yarim(iki, Yon::Sag));
        let sabit = aktar(Rect { x: 1500, y: 700, w: 400, h: 300 }, TAM_HD, iki, false);
        assert_eq!((sabit.w, sabit.h), (400, 300));
        assert_eq!(iceri_al(sabit, iki), sabit);
        // Eski ekrandan tasan pencere yenisinde tamamen gorunur.
        let tasan = aktar(Rect { x: -500, y: 900, w: 1000, h: 800 }, TAM_HD, iki, true);
        assert_eq!(iceri_al(tasan, iki), tasan);
    }

    #[test]
    fn ekran_secimi() {
        assert_eq!(ekran_sec(Ekran::Diger, 0, 1), None);
        assert_eq!(ekran_sec(Ekran::Sira(2), 0, 1), None);
        assert_eq!(ekran_sec(Ekran::Sira(1), 0, 1), Some(0));
        assert_eq!(ekran_sec(Ekran::Diger, 0, 2), Some(1));
        assert_eq!(ekran_sec(Ekran::Diger, 1, 2), Some(0));
        assert_eq!(ekran_sec(Ekran::Diger, 2, 3), Some(0));
        assert_eq!(ekran_sec(Ekran::Sira(3), 0, 3), Some(2));
        assert_eq!(ekran_sec(Ekran::Sira(0), 0, 3), None);
    }

    #[test]
    fn her_uygulamanin_adi_ve_exesi_var() {
        for x in UYGULAMALAR {
            assert!(!x.adlar.is_empty() || !takma_adlar(x.ad).is_empty(), "{}", x.ad);
            assert!(x.exe.iter().all(|e| e.ends_with(".exe") && *e == e.to_lowercase()), "{}", x.ad);
        }
    }
}
