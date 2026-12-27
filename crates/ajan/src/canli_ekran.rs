//! Canli Kontrol Modu acikken on plandaki pencerenin degisip degismedigini dusuk maliyetle izler.
//! Baslik, program adi, adres ya da piksel saklanmaz, yazilmaz, gonderilmez: bellekte yalniz pencere
//! kimligi ve oturuma ozel tuzla alinmis bolge ozetleri durur; disari yalniz sayaclar cikar.
//! Engelli, banka/odeme, parola ve yakalamaya kapali pencerelerin pikseline hic bakilmaz.
use ortak::{Desktop, Elements, Rect, WindowInfo};
use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering::SeqCst};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// Kapatmaya ve pencere degisimine tepki suresi.
const ARALIK: Duration = Duration::from_millis(250);
/// Piksel ornekleme araligi (ARALIK kati); ekran durgunsa seyreklesir.
const ORNEK_ARASI: u32 = 3;
const ORNEK_ARASI_DURGUN: u32 = 8;
const DURGUN_ESIGI: u32 = 10;

const SUTUN: usize = 8;
const SATIR: usize = 6;
/// Bir bolgenin kenarindaki ornek sayisi.
const KENAR: usize = 8;
const BOLGE: usize = SUTUN * SATIR;

/// Ortulu bolge `None`.
type Ozetler = [Option<u64>; BOLGE];

const KAPALI: u8 = 0;
const BEKLIYOR: u8 = 1;
const IZLIYOR: u8 = 2;
const KORUMALI: u8 = 3;

/// Pencere kimligi: tanitici, surec, surecin baslangici.
type Kimlik = (isize, u32, u64);

enum Goruntu {
    /// Pencere yok, kendi penceremiz ya da okunamadi.
    Yok,
    Korumali(Kimlik),
    Acik(Kimlik, Box<Ozetler>),
}

#[derive(Default)]
struct Onceki {
    kimlik: Option<Kimlik>,
    korumali: bool,
    ozet: Option<Box<Ozetler>>,
}

#[derive(Debug, PartialEq, Eq)]
enum Degisim {
    Yok,
    Pencere,
    Icerik,
}

impl Onceki {
    /// Oturumun ilk goruntusu baslangic sayilir, degisim degildir.
    fn isle(&mut self, g: Goruntu) -> Degisim {
        let (kimlik, korumali, ozet) = match g {
            Goruntu::Yok => return Degisim::Yok,
            Goruntu::Korumali(k) => (k, true, None),
            Goruntu::Acik(k, o) => (k, false, Some(o)),
        };
        let d = match self.kimlik {
            None => Degisim::Yok,
            Some(k) if k != kimlik || self.korumali != korumali => Degisim::Pencere,
            Some(_) => match (&self.ozet, &ozet) {
                (Some(a), Some(b)) if farkli(a, b) => Degisim::Icerik,
                _ => Degisim::Yok,
            },
        };
        *self = Onceki { kimlik: Some(kimlik), korumali, ozet };
        d
    }
}

/// Yalniz iki anda da gorunen bolgeler karsilastirilir: ustune kart gelmesi icerik degisimi degildir.
fn farkli(a: &Ozetler, b: &Ozetler) -> bool {
    a.iter().zip(b).any(|(a, b)| matches!((a, b), (Some(a), Some(b)) if a != b))
}

struct Izleyici {
    calisiyor: AtomicBool,
    /// Her `baslat`ta artar: hizli kapat-acta eski oturumun goruntusuyle karsilastirilmaz.
    oturum: AtomicU64,
    surum: AtomicU64,
    pencere: AtomicU64,
    icerik: AtomicU64,
    /// Son degisim, `gecen_ms` ile; 0: hic.
    son: AtomicU64,
    durum: AtomicU8,
}

impl Izleyici {
    const fn yeni() -> Self {
        Self {
            calisiyor: AtomicBool::new(false),
            oturum: AtomicU64::new(0),
            surum: AtomicU64::new(0),
            pencere: AtomicU64::new(0),
            icerik: AtomicU64::new(0),
            son: AtomicU64::new(0),
            durum: AtomicU8::new(KAPALI),
        }
    }

    fn sahiplen(&self) -> bool {
        self.calisiyor.compare_exchange(false, true, SeqCst, SeqCst).is_ok()
    }

    /// Sahiplenen parcacikta calisir. Birakirken yeniden bakar: tam cikarken acilan mod izleyicisiz kalmaz.
    fn yasa(&self, acik: &dyn Fn() -> bool, tur: &mut dyn FnMut()) {
        loop {
            while acik() {
                tur();
            }
            self.durum.store(KAPALI, SeqCst);
            self.calisiyor.store(false, SeqCst);
            if !acik() || !self.sahiplen() {
                return;
            }
        }
    }

    fn kaydet(&self, d: Degisim) {
        match d {
            Degisim::Yok => return,
            Degisim::Pencere => &self.pencere,
            Degisim::Icerik => &self.icerik,
        }
        .fetch_add(1, SeqCst);
        self.son.store(gecen_ms(), SeqCst);
        self.surum.fetch_add(1, SeqCst);
    }

    fn ozet(&self, acik: bool) -> String {
        let durum = match self.durum.load(SeqCst) {
            _ if !acik => return "Canlı ekran takibi kapalı.".into(),
            IZLIYOR => "izleniyor",
            KORUMALI => "korumalı pencere, içeriğe bakılmıyor",
            _ => "bekliyor",
        };
        let son = match self.son.load(SeqCst) {
            0 => "henüz değişim yok".into(),
            s => format!("son değişim {} sn önce", gecen_ms().saturating_sub(s) / 1000),
        };
        format!(
            "Canlı ekran takibi açık ({durum}): {} pencere, {} içerik değişimi, {son}.",
            self.pencere.load(SeqCst),
            self.icerik.load(SeqCst)
        )
    }
}

static IZLEYICI: Izleyici = Izleyici::yeni();

/// Surecteki ilk cagridan beri gecen sure; en az 1.
fn gecen_ms() -> u64 {
    static ILK: OnceLock<Instant> = OnceLock::new();
    ILK.get_or_init(Instant::now).elapsed().as_millis() as u64 + 1
}

/// Izleyiciyi baslatir; zaten calisiyorsa yalniz yeni oturum acar. Mod acildiktan SONRA cagrilir.
pub fn baslat() {
    if !crate::canli::acik() {
        return;
    }
    IZLEYICI.oturum.fetch_add(1, SeqCst);
    if !IZLEYICI.sahiplen() {
        return;
    }
    let acildi = std::thread::Builder::new().name("canli-ekran".into()).spawn(|| {
        let mut t = Tur::yeni();
        IZLEYICI.yasa(&crate::canli::acik, &mut || {
            // Tek turun cokmesi izleyiciyi "calisiyor" gorunurken olu birakmasin.
            if catch_unwind(AssertUnwindSafe(|| t.at(&IZLEYICI))).is_err() {
                t.onceki = Onceki::default();
            }
            std::thread::sleep(ARALIK);
        });
    });
    if acildi.is_err() {
        IZLEYICI.calisiyor.store(false, SeqCst);
    }
}

/// Kullaniciya gosterilebilir durum; pencere adi ya da icerik gecmez.
pub fn ozet() -> String {
    IZLEYICI.ozet(crate::canli::acik())
}

/// Ekran her degistiginde artar, hic azalmaz. Adimdan once ve sonra okunup karsilastirilir.
/// Ornekleme aralikli oldugundan ayni kalmasi "degismedi" kaniti degildir.
pub fn surum() -> u64 {
    IZLEYICI.surum.load(SeqCst)
}

struct Tur {
    masaustu: ogeler::WinDesktop,
    ogeler: ogeler::UiaElements,
    tuz: RandomState,
    onceki: Onceki,
    oturum: u64,
    on: isize,
    /// Sonraki orneklemeye kalan tur.
    kalan: u32,
    durgun: u32,
}

impl Tur {
    fn yeni() -> Self {
        Self {
            masaustu: ogeler::WinDesktop::new(),
            ogeler: ogeler::UiaElements::new(),
            tuz: RandomState::new(),
            onceki: Onceki::default(),
            oturum: 0,
            on: 0,
            kalan: 0,
            durgun: 0,
        }
    }

    fn at(&mut self, iz: &Izleyici) {
        let oturum = iz.oturum.load(SeqCst);
        if oturum != self.oturum {
            self.oturum = oturum;
            self.tuz = RandomState::new();
            self.onceki = Onceki::default();
            self.kalan = 0;
            self.durgun = 0;
        }
        let on = sistem::on_plan();
        if on == self.on && self.kalan > 0 {
            self.kalan -= 1;
            return;
        }
        self.on = on;
        let g = self.bak();
        // Bakarken kapandiysa ya da yeniden acildiysa sonuc eski oturumundur.
        if !crate::canli::acik() || iz.oturum.load(SeqCst) != oturum {
            return;
        }
        iz.durum.store(
            match g {
                Goruntu::Yok => BEKLIYOR,
                Goruntu::Korumali(_) => KORUMALI,
                Goruntu::Acik(..) => IZLIYOR,
            },
            SeqCst,
        );
        let d = self.onceki.isle(g);
        self.durgun = if d == Degisim::Yok { self.durgun.saturating_add(1) } else { 0 };
        self.kalan = if self.durgun >= DURGUN_ESIGI { ORNEK_ARASI_DURGUN } else { ORNEK_ARASI } - 1;
        iz.kaydet(d);
    }

    fn bak(&self) -> Goruntu {
        let Some(w) = self.ondeki() else { return Goruntu::Yok };
        let k = kimlik(&w);
        if self.gizli(&w) {
            return Goruntu::Korumali(k);
        }
        let Some(o) = sistem::ornekle(w.hwnd, w.rect, &self.tuz) else { return Goruntu::Yok };
        // Ornekleme sirasinda pencere, yeri ya da sayfa degistiyse ozet atilir.
        match self.ondeki() {
            Some(s) if kimlik(&s) == k && s.rect == w.rect && !korumali(&s) => Goruntu::Acik(k, Box::new(o)),
            _ => Goruntu::Yok,
        }
    }

    fn ondeki(&self) -> Option<WindowInfo> {
        self.masaustu.foreground().ok().flatten().filter(|w| w.pid != std::process::id() && !w.rect.is_empty())
    }

    /// Belirsizde evet: bakmamak zararsizdir.
    fn gizli(&self, w: &WindowInfo) -> bool {
        if korumali(w) || sistem::yakalamaya_kapali(w.hwnd) {
            return true;
        }
        match self.ogeler.focused() {
            Ok(o) if !o.as_ref().is_some_and(|o| o.password) => {}
            _ => return true,
        }
        match self.ogeler.focused_document_url() {
            Ok(Some((h, a))) if h == w.hwnd => banka_adresi(&a),
            Ok(_) => tarayici(&w.exe),
            Err(_) => true,
        }
    }
}

fn kimlik(w: &WindowInfo) -> Kimlik {
    (w.hwnd, w.pid, w.start_time)
}

fn korumali(w: &WindowInfo) -> bool {
    w.elevated || w.start_time == 0 || guvenlik::is_blocked_window(w) || guvenlik::is_banking_or_checkout(w)
}

/// Adresi okunamayan tarayici sayfasi banka olabilir.
fn tarayici(exe: &str) -> bool {
    let ad = exe.to_ascii_lowercase();
    matches!(
        ad.strip_suffix(".exe").unwrap_or(&ad),
        "chrome" | "msedge" | "firefox" | "brave" | "opera" | "vivaldi" | "chromium" | "yandex" | "browser" | "arc"
    )
}

fn banka_adresi(adres: &str) -> bool {
    let a = adres.split_once("://").map_or(adres, |x| x.1);
    let a = a.split(['/', '?', '#', '\\']).next().unwrap_or("");
    let a = a.rsplit('@').next().unwrap_or("");
    let host = a.split(':').next().unwrap_or("");
    !host.is_empty() && guvenlik::is_banking_host(host)
}

/// `i`. bolgenin masaustundeki alani.
fn bolge(r: Rect, i: usize) -> Rect {
    let (sx, sy) = ((i % SUTUN) as i32, (i / SUTUN) as i32);
    let (x, y) = (r.w * sx / SUTUN as i32, r.h * sy / SATIR as i32);
    let (x2, y2) = (r.w * (sx + 1) / SUTUN as i32, r.h * (sy + 1) / SATIR as i32);
    Rect { x: r.x + x, y: r.y + y, w: x2 - x, h: y2 - y }
}

fn kesisir(a: Rect, b: Rect) -> bool {
    !a.is_empty() && !b.is_empty() && a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}

/// Orneklenmis BGRA pikselleri bolge ozetlerine indirir; ortulen bolge ozetlenmez.
fn ozetle(piksel: &[u8], r: Rect, ortenler: &[Rect], tuz: &RandomState) -> Ozetler {
    let satir_boyu = SUTUN * KENAR * 4;
    std::array::from_fn(|i| {
        let alan = bolge(r, i);
        if ortenler.iter().any(|o| kesisir(*o, alan)) {
            return None;
        }
        let mut b = [0u8; KENAR * KENAR * 4];
        for (y, hedef) in b.chunks_exact_mut(KENAR * 4).enumerate() {
            let bas = (i / SUTUN * KENAR + y) * satir_boyu + i % SUTUN * KENAR * 4;
            hedef.copy_from_slice(piksel.get(bas..bas + KENAR * 4)?);
        }
        Some(tuz.hash_one(b))
    })
}

#[cfg(windows)]
mod sistem {
    use super::*;
    use std::ffi::c_void;
    use windows::Win32::Foundation::{HWND, RECT};
    use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindow, GetWindowDisplayAffinity, GetWindowRect, IsIconic, IsWindowVisible, GW_HWNDPREV,
    };

    #[link(name = "user32")]
    extern "system" {
        fn SetThreadDpiAwarenessContext(c: isize) -> isize;
    }
    const WDA_EXCLUDEFROMCAPTURE: u32 = 0x11;
    /// Z sirasi yururken degisebilir; dongu sonsuza gitmesin.
    const EN_COK_PENCERE: usize = 2000;

    /// Koordinatlar fiziksel piksel olsun; birakilinca eski haline doner.
    struct Fiziksel(isize);
    impl Fiziksel {
        fn yeni() -> Self {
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

    fn tanitici(h: isize) -> HWND {
        HWND(h as *mut c_void)
    }

    pub(super) fn on_plan() -> isize {
        unsafe { GetForegroundWindow() }.0 as isize
    }

    fn yakalama(h: HWND) -> Option<u32> {
        let mut a = 0u32;
        unsafe { GetWindowDisplayAffinity(h, &mut a) }.ok().map(|_| a)
    }

    pub(super) fn yakalamaya_kapali(h: isize) -> bool {
        yakalama(tanitici(h)) != Some(0)
    }

    /// `h`nin ustundeki gorunur pencereler. Yakalamadan dislananlar goruntuye zaten girmez.
    fn ortenler(h: HWND) -> Option<Vec<Rect>> {
        let mut v = Vec::new();
        let mut c = h;
        for _ in 0..EN_COK_PENCERE {
            c = match unsafe { GetWindow(c, GW_HWNDPREV) } {
                Ok(c) if !c.is_invalid() => c,
                _ => return Some(v),
            };
            if !unsafe { IsWindowVisible(c) }.as_bool() || unsafe { IsIconic(c) }.as_bool() {
                continue;
            }
            let mut pelerin = 0u32;
            let okundu = unsafe { DwmGetWindowAttribute(c, DWMWA_CLOAKED, (&raw mut pelerin).cast(), 4) }.is_ok();
            if (okundu && pelerin != 0) || yakalama(c) == Some(WDA_EXCLUDEFROMCAPTURE) {
                continue;
            }
            let mut r = RECT::default();
            if unsafe { GetWindowRect(c, &mut r) }.is_ok() {
                v.push(Rect { x: r.left, y: r.top, w: r.right - r.left, h: r.bottom - r.top });
            }
        }
        None
    }

    struct Tuval {
        ekran: HDC,
        dc: HDC,
        resim: HBITMAP,
        eski: HGDIOBJ,
    }
    impl Drop for Tuval {
        fn drop(&mut self) {
            unsafe {
                if !self.eski.is_invalid() {
                    SelectObject(self.dc, self.eski);
                }
                if !self.resim.is_invalid() {
                    let _ = DeleteObject(self.resim);
                }
                if !self.dc.is_invalid() {
                    let _ = DeleteDC(self.dc);
                }
                if !self.ekran.is_invalid() {
                    ReleaseDC(None, self.ekran);
                }
            }
        }
    }

    /// Pencerenin alanini kucuk bir izgaraya ornekler; piksel bu islevden cikmaz, bellegi de silinir.
    pub(super) fn ornekle(h: isize, r: Rect, tuz: &RandomState) -> Option<Ozetler> {
        let _f = Fiziksel::yeni();
        let (w, y) = (SUTUN * KENAR, SATIR * KENAR);
        let once = ortenler(tanitici(h))?;
        let bilgi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w as i32,
                biHeight: -(y as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        unsafe {
            let mut t = Tuval {
                ekran: GetDC(None),
                dc: HDC::default(),
                resim: HBITMAP::default(),
                eski: HGDIOBJ::default(),
            };
            if t.ekran.is_invalid() {
                return None;
            }
            t.dc = CreateCompatibleDC(t.ekran);
            if t.dc.is_invalid() {
                return None;
            }
            let mut bit: *mut c_void = std::ptr::null_mut();
            t.resim = CreateDIBSection(t.ekran, &bilgi, DIB_RGB_COLORS, &mut bit, None, 0).ok()?;
            t.eski = SelectObject(t.dc, t.resim);
            if bit.is_null() || t.eski.is_invalid() {
                return None;
            }
            // Ortalama almadan tek tek piksel secer: en ucuzu.
            SetStretchBltMode(t.dc, COLORONCOLOR);
            let cizildi = StretchBlt(t.dc, 0, 0, w as i32, y as i32, t.ekran, r.x, r.y, r.w, r.h, SRCCOPY).as_bool();
            let _ = GdiFlush();
            let piksel = std::slice::from_raw_parts_mut(bit.cast::<u8>(), w * y * 4);
            // Ornekleme sirasinda uste gelen pencerenin pikseli de ozetlenmesin.
            let sonuc = ortenler(tanitici(h)).filter(|_| cizildi).map(|mut v| {
                v.extend(once);
                ozetle(piksel, r, &v, tuz)
            });
            piksel.fill(0);
            sonuc
        }
    }
}

#[cfg(not(windows))]
mod sistem {
    use super::*;
    pub(super) fn on_plan() -> isize {
        0
    }
    pub(super) fn yakalamaya_kapali(_: isize) -> bool {
        true
    }
    pub(super) fn ornekle(_: isize, _: Rect, _: &RandomState) -> Option<Ozetler> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    const R: Rect = Rect { x: 100, y: 50, w: 803, h: 607 };

    fn acik(h: isize, o: Ozetler) -> Goruntu {
        Goruntu::Acik((h, 1, 1), Box::new(o))
    }

    fn pencere(exe: &str, title: &str) -> WindowInfo {
        WindowInfo { hwnd: 1, pid: 2, start_time: 3, exe: exe.into(), title: title.into(), rect: R, foreground: true, elevated: false }
    }

    #[test]
    fn ilk_goruntu_degisim_degil_sonrakiler_ayirt_edilir() {
        let mut o = Onceki::default();
        let (a, mut b) = ([Some(1); BOLGE], [Some(1); BOLGE]);
        b[7] = Some(2);
        assert_eq!(o.isle(acik(1, a)), Degisim::Yok);
        assert_eq!(o.isle(acik(1, a)), Degisim::Yok);
        assert_eq!(o.isle(acik(1, b)), Degisim::Icerik);
        assert_eq!(o.isle(Goruntu::Yok), Degisim::Yok);
        assert_eq!(o.isle(acik(2, b)), Degisim::Pencere);
    }

    #[test]
    fn korumali_pencerede_ozet_kalmaz() {
        let mut o = Onceki::default();
        o.isle(acik(1, [Some(1); BOLGE]));
        assert_eq!(o.isle(Goruntu::Korumali((1, 1, 1))), Degisim::Pencere);
        assert!(o.ozet.is_none());
        assert_eq!(o.isle(Goruntu::Korumali((1, 1, 1))), Degisim::Yok);
    }

    #[test]
    fn ortulen_bolge_degisim_sayilmaz() {
        let mut b = [Some(1); BOLGE];
        b[0] = None;
        assert!(!farkli(&[Some(1); BOLGE], &b));
        let tuz = RandomState::new();
        let piksel = vec![9u8; BOLGE * KENAR * KENAR * 4];
        let o = ozetle(&piksel, R, &[bolge(R, 0)], &tuz);
        assert_eq!(o.iter().filter(|x| x.is_none()).count(), 1);
        assert!(o[0].is_none());
    }

    #[test]
    fn tek_piksel_yalniz_kendi_bolgesini_degistirir() {
        let tuz = RandomState::new();
        let mut piksel = vec![0u8; BOLGE * KENAR * KENAR * 4];
        let a = ozetle(&piksel, R, &[], &tuz);
        // Ikinci satirin ucuncu bolgesi.
        piksel[(KENAR * SUTUN * KENAR + 2 * KENAR) * 4] = 1;
        let b = ozetle(&piksel, R, &[], &tuz);
        let fark: Vec<usize> = (0..BOLGE).filter(|i| a[*i] != b[*i]).collect();
        assert_eq!(fark, [SUTUN + 2]);
    }

    #[test]
    fn bolgeler_pencereyi_bosluksuz_kaplar() {
        let alan: i32 = (0..BOLGE).map(|i| bolge(R, i)).map(|r| r.w * r.h).sum();
        assert_eq!(alan, R.w * R.h);
        let son = bolge(R, BOLGE - 1);
        assert_eq!((son.x + son.w, son.y + son.h), (R.x + R.w, R.y + R.h));
    }

    #[test]
    fn guvenlik_kisitlari_korunur() {
        assert!(korumali(&pencere("chrome.exe", "Akbank İnternet Bankacılığı")));
        assert!(korumali(&pencere("consent.exe", "")));
        assert!(korumali(&WindowInfo { elevated: true, ..pencere("notepad.exe", "Not") }));
        assert!(korumali(&WindowInfo { start_time: 0, ..pencere("notepad.exe", "Not") }));
        assert!(!korumali(&pencere("notepad.exe", "Not")));
        assert!(banka_adresi("https://www.akbank.com/giris"));
        assert!(banka_adresi("https://ornek.com@www.akbank.com:443/"));
        assert!(!banka_adresi("https://ornek.com/form"));
        assert!(tarayici("msedge.exe") && !tarayici("notepad.exe"));
    }

    #[test]
    fn cikarken_yeniden_acilan_mod_izleyicisiz_kalmaz() {
        let iz = Izleyici::yeni();
        assert!(iz.sahiplen());
        assert!(!iz.sahiplen(), "ikinci izleyici acilmaz");
        // acik, kapali, (birakti) yeniden acik, acik, kapali, kapali
        let sira = [true, false, true, true, false, false];
        let (n, tur) = (Cell::new(0), Cell::new(0));
        iz.yasa(
            &|| {
                let i = n.replace(n.get() + 1);
                sira.get(i).copied().unwrap_or(false)
            },
            &mut || tur.set(tur.get() + 1),
        );
        assert_eq!(tur.get(), 2);
        assert!(iz.sahiplen(), "durunca yeniden baslatilabilir");
    }

    #[test]
    fn surum_yalniz_degisimde_artar_ve_ozet_sayac_verir() {
        let iz = Izleyici::yeni();
        iz.kaydet(Degisim::Yok);
        assert_eq!(iz.surum.load(SeqCst), 0);
        iz.kaydet(Degisim::Pencere);
        iz.kaydet(Degisim::Icerik);
        assert_eq!(iz.surum.load(SeqCst), 2);
        assert!(iz.ozet(false).contains("kapalı"));
        assert!(iz.ozet(true).contains("1 pencere, 1 içerik"));
    }
}
