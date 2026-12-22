//! "Goster, ogrensin" icin gecici fare/klavye kaydi. Nobetten (`kanca.rs`) ayridir: yalniz `Kayitci`
//! yasadikca calisir, hicbir olayi yutmaz ve programlarin urettigi (INJECTED) girdiyi almaz.
//! Kanca yalniz kuyruga koyar; ogeye bakma, parola denetimi ve saklama karari alicinindir.
//! Ajan'in kendi pencerelerine giden tik ve tuslar kuyruga hic girmez.
use ortak::{Button, Result};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::SyncSender;
use std::sync::Arc;
use std::time::{Duration, Instant};
use unicode_normalization::UnicodeNormalization;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Basili {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub win: bool,
    /// Sag Alt; Turkce duzende Ctrl+Alt sayilir ve isaret yazar.
    pub altgr: bool,
    pub buyuk_kilit: bool,
}

/// Ham tus. `Debug` bilerek yok: gunluge ya da hata metnine yazilmasin.
#[derive(Clone, Copy)]
pub struct HamTus {
    pub vk: u16,
    pub tarama: u32,
    pub basili: Basili,
    /// Ondeki pencerenin klavye duzeni (HKL).
    pub duzen: isize,
}

#[derive(Clone, Copy)]
pub enum HamTur {
    Bas { dugme: Button, x: i32, y: i32, basili: Basili },
    Birak { dugme: Button, x: i32, y: i32 },
    /// Cark ham degeri (120 = bir adim); dikey>0 asagi, yatay>0 saga.
    Teker { yatay: i32, dikey: i32, x: i32, y: i32 },
    Tus(HamTus),
}

#[derive(Clone, Copy)]
pub struct HamOlay {
    pub an: Instant,
    /// Bu olaydan once odagi tasiyabilecek kac basis olmustu.
    pub odak_no: u64,
    /// Tusta ondeki, farede imlecin altindaki ust pencere.
    pub pencere: isize,
    /// O andaki on pencere.
    pub on: isize,
    pub tur: HamTur,
}
impl HamOlay {
    /// Klavye odagini baska ogeye tasiyabilir mi?
    pub fn odak_tasir(&self) -> bool {
        match self.tur {
            HamTur::Bas { .. } | HamTur::Birak { .. } => true,
            HamTur::Teker { .. } => false,
            HamTur::Tus(t) => tus_odak_tasir(t.vk, t.basili),
        }
    }
}

/// Alicinin kanca parcacigiyla paylastigi durum.
#[derive(Clone, Default)]
pub struct KayitDurumu {
    odak_no: Arc<AtomicU64>,
    kayip: Arc<AtomicBool>,
}
impl KayitDurumu {
    pub fn odak_no(&self) -> u64 {
        self.odak_no.load(Ordering::SeqCst)
    }
    /// Kuyruk doldu ya da kanca oldu: eksik kayit guvenle oynatilamaz.
    pub fn kayip(&self) -> bool {
        self.kayip.load(Ordering::SeqCst)
    }
    pub fn kayip_say(&self) {
        self.kayip.store(true, Ordering::SeqCst);
    }
}

const TAB: u16 = 0x09;
const ENTER: u16 = 0x0D;
const ESC: u16 = 0x1B;
const BOSLUK: u16 = 0x20;
const GERI: u16 = 0x08;

/// Alt/Ctrl/Shift/Win ve kilit tuslari tek basina is yapmaz.
fn degistirici(vk: u16) -> bool {
    matches!(vk, 0x10..=0x12 | 0x14 | 0x5B | 0x5C | 0x90 | 0x91 | 0xA0..=0xA5)
}

fn isaret_yazar(b: Basili, vk: u16) -> bool {
    !b.win && b.ctrl == b.alt && !(b.ctrl && vk == BOSLUK)
}

fn tus_odak_tasir(vk: u16, b: Basili) -> bool {
    !degistirici(vk) && (matches!(vk, TAB | ENTER | ESC | 0x5D | 0x70..=0x87) || b.win || b.ctrl != b.alt || (b.ctrl && (vk == BOSLUK || !b.altgr)))
}

/// Caps Lock'u olaylardan izler. GetKeyState, is parcacigi tus iletisi okudukca guncellenir; kanca
/// parcacigi hic okumaz, o yuzden orada bayat kalabilir.
#[derive(Default)]
#[cfg_attr(not(windows), allow(dead_code))]
struct BuyukKilit {
    acik: bool,
    basili: bool,
    son: Option<Instant>,
}
#[cfg_attr(not(windows), allow(dead_code))]
impl BuyukKilit {
    /// Basili tutulan tusun yinelemeleri durumu degistirmez.
    fn olay(&mut self, asagi: bool) {
        self.acik ^= asagi && !self.basili;
        self.basili = asagi;
        self.son = Some(Instant::now());
    }
    /// Kacirilan basista sistemdeki durum esas alinir; yeni basilmissa sistem henuz islememis olabilir.
    fn esitle(&mut self, sistem: bool) {
        if self.son.is_none_or(|t| t.elapsed() > Duration::from_secs(1)) {
            self.acik = sistem;
        }
    }
}

/// Tusun anlami.
#[derive(Clone, PartialEq, Eq)]
pub enum Cozum {
    Yazi(String),
    /// Bir karakter geri silme.
    Geri,
    /// `Input::key` bicimi: "ctrl+s", "enter".
    Kisayol(String),
    /// Bir sey yapti ama yeniden basilabilecek adi yok.
    Taninmadi,
    /// Degistirici, olu tus ya da ses tusu gibi kayda girmeyen.
    Yok,
}

/// Duzenden yazi: `Ok(metin)`, olu tusta `Err(isaret)`; yazi yoksa bos metin.
type Yazici<'a> = &'a dyn Fn(&HamTus, Basili) -> std::result::Result<String, char>;

/// Tuslari sirayla yaziya cevirir; bekleyen olu tusu (^ ¨ ´ ` ~) kendisi tutar ki kullanicinin
/// yazdigi yerdeki olu tus durumu bozulmasin.
#[derive(Default)]
pub struct Cevirici {
    olu: Option<char>,
}
impl Cevirici {
    pub fn cevir(&mut self, t: &HamTus) -> Cozum {
        self.cevir_ile(t, &duzenden)
    }

    /// Fare tiki ya da pencere degisimi bekleyen olu tusu dusurur.
    pub fn birak(&mut self) {
        self.olu = None;
    }

    fn cevir_ile(&mut self, t: &HamTus, yaz: Yazici) -> Cozum {
        if degistirici(t.vk) {
            return Cozum::Yok;
        }
        let b = t.basili;
        // Alt+sayi blogu karakter kodu yazar: sonucu bilinemez.
        if b.alt && !b.ctrl && (0x60..=0x69).contains(&t.vk) {
            return Cozum::Taninmadi;
        }
        if isaret_yazar(b, t.vk) && !matches!(t.vk, TAB | ENTER | ESC | GERI) {
            match yaz(t, b) {
                Err(isaret) => {
                    let onceki = self.olu.replace(isaret);
                    return match onceki {
                        // Windows iki olu tusta ikisini de yazar.
                        Some(o) => {
                            self.olu = None;
                            Cozum::Yazi([o, isaret].iter().collect())
                        }
                        None => Cozum::Yok,
                    };
                }
                Ok(s) if !s.is_empty() && !s.chars().any(char::is_control) => {
                    return Cozum::Yazi(match self.olu.take() {
                        Some(o) => birlestir(o, &s),
                        None => s,
                    });
                }
                Ok(_) => {}
            }
        }
        let bekleyen = self.olu.take().is_some();
        let sade = b == Basili { buyuk_kilit: b.buyuk_kilit, shift: b.shift, ..Default::default() };
        if t.vk == GERI && sade {
            // Bekleyen olu tusun ustune basilan geri silme yalniz onu iptal eder.
            return if bekleyen { Cozum::Yok } else { Cozum::Geri };
        }
        kisayol(t, yaz)
    }
}

fn birlestir(olu: char, s: &str) -> String {
    if s == " " {
        return olu.to_string();
    }
    let ek = match olu {
        '^' | '\u{2c6}' => '\u{302}',
        '´' | '\'' => '\u{301}',
        '`' => '\u{300}',
        '¨' | '"' => '\u{308}',
        '~' | '\u{2dc}' => '\u{303}',
        'ˇ' => '\u{30c}',
        '˘' => '\u{306}',
        '°' | '˚' => '\u{30a}',
        '˙' => '\u{307}',
        '˝' => '\u{30b}',
        '¸' => '\u{327}',
        '˛' => '\u{328}',
        _ => return format!("{olu}{s}"),
    };
    let mut c = s.chars();
    let Some(ilk) = c.next() else { return olu.to_string() };
    let bir: String = [ilk, ek].into_iter().nfc().collect();
    match bir.chars().count() {
        1 => bir + c.as_str(),
        _ => format!("{olu}{s}"),
    }
}

fn kisayol(t: &HamTus, yaz: Yazici) -> Cozum {
    let ad: String = match t.vk {
        ENTER => "enter".into(),
        TAB => "tab".into(),
        ESC => "esc".into(),
        BOSLUK => "space".into(),
        GERI => "backspace".into(),
        0x21 => "pageup".into(),
        0x22 => "pagedown".into(),
        0x23 => "end".into(),
        0x24 => "home".into(),
        0x25 => "left".into(),
        0x26 => "up".into(),
        0x27 => "right".into(),
        0x28 => "down".into(),
        0x2C => "printscreen".into(),
        0x2D => "insert".into(),
        0x2E => "delete".into(),
        0x5D => "menu".into(),
        0x6B => "plus".into(),
        0x6D => "minus".into(),
        0x70..=0x87 => format!("f{}", t.vk - 0x6F),
        // Kisayollar VK koduyla taninir; "ctrl+i" her duzende VK_I'dir.
        0x30..=0x39 | 0x41..=0x5A => char::from(t.vk as u8).to_ascii_lowercase().to_string(),
        0x60..=0x69 => (t.vk - 0x60).to_string(),
        // Ses, medya ve tarayici tuslari isin parcasi degil.
        0xA6..=0xB7 => return Cozum::Yok,
        _ => match yaz(t, Basili::default()) {
            // Turkce "i" gibi ASCII harf veren OEM tusu "ctrl+i" yazilsa VK_I sanilir.
            Ok(s) if s.chars().count() == 1 && !s.chars().any(|c| c.is_ascii_alphanumeric() || c.is_control()) => s,
            _ => return Cozum::Taninmadi,
        },
    };
    let b = t.basili;
    let mut parca: Vec<&str> = Vec::new();
    for (var, ad) in [(b.win, "win"), (b.ctrl, "ctrl"), (b.alt, "alt"), (b.shift, "shift")] {
        if var {
            parca.push(ad);
        }
    }
    parca.push(&ad);
    Cozum::Kisayol(parca.join("+"))
}

/// Kayit kancasi. Birakilinca kancalar kalkar.
pub struct Kayitci {
    durum: KayitDurumu,
    #[cfg(windows)]
    _kanca: win::Parcacik,
}
impl Kayitci {
    /// Olaylari `gonder`e koyar; `en_cok` dolunca ya da alici gidince kancalar kendiliginden kalkar.
    #[cfg(windows)]
    pub fn baslat(gonder: SyncSender<HamOlay>, en_cok: Duration) -> Result<Self> {
        let durum = KayitDurumu::default();
        Ok(Self { _kanca: win::Parcacik::baslat(gonder, en_cok, durum.clone())?, durum })
    }
    #[cfg(not(windows))]
    pub fn baslat(_: SyncSender<HamOlay>, _: Duration) -> Result<Self> {
        Err(ortak::Error::Unsupported("girdi kaydı yalnız Windows'ta var".into()))
    }

    pub fn durum(&self) -> KayitDurumu {
        self.durum.clone()
    }
}

#[cfg(windows)]
use win::duzenden;
#[cfg(windows)]
pub use win::pencere_sinifi;

#[cfg(not(windows))]
fn duzenden(_: &HamTus, _: Basili) -> std::result::Result<String, char> {
    Ok(String::new())
}
#[cfg(not(windows))]
pub fn pencere_sinifi(_: isize) -> String {
    String::new()
}

#[cfg(windows)]
mod win {
    use super::*;
    use crate::dpi::PhysicalPixels;
    use crate::os_err;
    use ortak::Error;
    use std::cell::RefCell;
    use std::sync::mpsc::{sync_channel, TrySendError};
    use std::thread::JoinHandle;
    use windows::Win32::Foundation::*;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Threading::*;
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    use windows::Win32::UI::WindowsAndMessaging::*;

    /// Windows yavas kalan kancayi haber vermeden kaldirir: ara sira yenisi kurulur.
    const YENILE_MS: u32 = 3000;

    pub(super) struct Parcacik {
        is: Option<JoinHandle<()>>,
        tid: u32,
        cik: Arc<AtomicBool>,
    }

    struct Kanca {
        gonder: SyncSender<HamOlay>,
        durum: KayitDurumu,
        ben: u32,
        bitti: bool,
        kilit: BuyukKilit,
    }

    /// Yeni is parcaciginin tus durumu sistemdekinden baslar.
    fn sistemde_buyuk() -> Option<bool> {
        std::thread::spawn(|| unsafe { GetKeyState(i32::from(VK_CAPITAL.0)) } & 1 != 0).join().ok()
    }

    thread_local! {
        static KANCA: RefCell<Option<Kanca>> = const { RefCell::new(None) };
    }

    fn sahip(h: HWND) -> (u32, u32) {
        let mut p = 0;
        let t = unsafe { GetWindowThreadProcessId(h, Some(&mut p)) };
        (t, p)
    }

    fn basili(buyuk_kilit: bool) -> Basili {
        // Eszamansiz durum: kacirilan bir birakma olayi degistiriciyi takili birakmaz.
        let d = |k: VIRTUAL_KEY| unsafe { GetAsyncKeyState(i32::from(k.0)) } < 0;
        Basili {
            shift: d(VK_SHIFT),
            ctrl: d(VK_CONTROL),
            alt: d(VK_MENU),
            win: d(VK_LWIN) || d(VK_RWIN),
            altgr: d(VK_RMENU),
            buyuk_kilit,
        }
    }

    impl Kanca {
        fn koy(&mut self, pencere: HWND, on: HWND, tur: HamTur) {
            // Kendi pencerelerimize giden hicbir sey kuyruga girmez.
            if pencere.is_invalid() || sahip(pencere).1 == self.ben {
                return;
            }
            let no = &self.durum.odak_no;
            let o = HamOlay {
                an: Instant::now(),
                odak_no: no.load(Ordering::SeqCst),
                pencere: pencere.0 as isize,
                on: on.0 as isize,
                tur,
            };
            if o.odak_tasir() {
                no.fetch_add(1, Ordering::SeqCst);
            }
            match self.gonder.try_send(o) {
                Ok(()) => {}
                Err(TrySendError::Full(_)) => self.durum.kayip_say(),
                Err(TrySendError::Disconnected(_)) => self.bitti = true,
            }
        }

        fn tus(&mut self, k: &KBDLLHOOKSTRUCT) {
            let on = unsafe { GetForegroundWindow() };
            let (tid, _) = sahip(on);
            let duzen = unsafe { GetKeyboardLayout(tid) }.0 as isize;
            let t = HamTus { vk: k.vkCode as u16, tarama: k.scanCode, basili: basili(self.kilit.acik), duzen };
            if !degistirici(t.vk) {
                self.koy(on, on, HamTur::Tus(t));
            }
        }

        fn fare(&mut self, ileti: u32, m: &MSLLHOOKSTRUCT) {
            let (x, y) = (m.pt.x, m.pt.y);
            let deger = i32::from((m.mouseData >> 16) as u16 as i16);
            let acik = self.kilit.acik;
            let bas = |dugme| HamTur::Bas { dugme, x, y, basili: basili(acik) };
            let birak = |dugme| HamTur::Birak { dugme, x, y };
            let tur = match ileti {
                WM_LBUTTONDOWN => bas(Button::Left),
                WM_RBUTTONDOWN => bas(Button::Right),
                WM_MBUTTONDOWN => bas(Button::Middle),
                WM_LBUTTONUP => birak(Button::Left),
                WM_RBUTTONUP => birak(Button::Right),
                WM_MBUTTONUP => birak(Button::Middle),
                WM_MOUSEWHEEL => HamTur::Teker { yatay: 0, dikey: -deger, x, y },
                WM_MOUSEHWHEEL => HamTur::Teker { yatay: deger, dikey: 0, x, y },
                _ => return,
            };
            // Baska surecin penceresine ileti gondermez; bu parcacigin penceresi yok.
            let (alt, on) = unsafe { (GetAncestor(WindowFromPoint(m.pt), GA_ROOT), GetForegroundWindow()) };
            self.koy(alt, on, tur);
        }
    }

    fn ile(f: impl FnOnce(&mut Kanca)) {
        KANCA.with(|k| {
            if let Ok(mut k) = k.try_borrow_mut() {
                if let Some(k) = k.as_mut() {
                    f(k);
                }
            }
        });
    }

    unsafe extern "system" fn klavye(kod: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        if kod == HC_ACTION as i32 {
            let k = &*(lp.0 as *const KBDLLHOOKSTRUCT);
            // Baska programin bastigi Caps Lock da kullanicinin yazdigini degistirir.
            if k.vkCode == u32::from(VK_CAPITAL.0) {
                ile(|s| s.kilit.olay(!k.flags.contains(LLKHF_UP)));
            }
            if (k.flags & (LLKHF_INJECTED | LLKHF_LOWER_IL_INJECTED | LLKHF_UP)).0 == 0 {
                ile(|s| s.tus(k));
            }
        }
        CallNextHookEx(None, kod, wp, lp)
    }

    unsafe extern "system" fn fare(kod: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        if kod == HC_ACTION as i32 && wp.0 as u32 != WM_MOUSEMOVE {
            let m = &*(lp.0 as *const MSLLHOOKSTRUCT);
            if m.flags & (LLMHF_INJECTED | LLMHF_LOWER_IL_INJECTED) == 0 {
                ile(|s| s.fare(wp.0 as u32, m));
            }
        }
        CallNextHookEx(None, kod, wp, lp)
    }

    struct Kancalar([HHOOK; 2]);
    impl Kancalar {
        fn kur() -> Result<Self> {
            unsafe {
                let m = GetModuleHandleW(None).map_err(|e| os_err("GetModuleHandleW", e))?;
                let k = SetWindowsHookExW(WH_KEYBOARD_LL, Some(klavye), m, 0).map_err(|e| os_err("klavye kancasi", e))?;
                match SetWindowsHookExW(WH_MOUSE_LL, Some(fare), m, 0) {
                    Ok(f) => Ok(Self([k, f])),
                    Err(e) => {
                        let _ = UnhookWindowsHookEx(k);
                        Err(os_err("fare kancasi", e))
                    }
                }
            }
        }
    }
    impl Drop for Kancalar {
        fn drop(&mut self) {
            for h in self.0 {
                let _ = unsafe { UnhookWindowsHookEx(h) };
            }
        }
    }

    impl Parcacik {
        pub(super) fn baslat(gonder: SyncSender<HamOlay>, en_cok: Duration, durum: KayitDurumu) -> Result<Self> {
            let cik = Arc::new(AtomicBool::new(false));
            let (tx, rx) = sync_channel(1);
            let (c, d) = (cik.clone(), durum.clone());
            let is = std::thread::Builder::new()
                .name("giris-kayit".into())
                .spawn(move || {
                    let son = Instant::now() + en_cok;
                    let k = Kanca { gonder, durum, ben: std::process::id(), bitti: false, kilit: BuyukKilit::default() };
                    dongu(k, son, &c, &tx);
                    // Istenmeden ve suresi dolmadan biterse kayit eksiktir. Kuyruk kapanmadan yazilir:
                    // alici, kapanan kuyrugun nedenini buradan anlar.
                    if !c.load(Ordering::SeqCst) && Instant::now() < son {
                        d.kayip_say();
                    }
                    KANCA.with(|k| k.borrow_mut().take());
                })
                .map_err(|e| Error::Os(e.to_string()))?;
            let mut p = Parcacik { is: Some(is), tid: 0, cik };
            p.tid = rx.recv().map_err(|_| Error::Os("kayit parcacigi baslamadi".into()))??;
            Ok(p)
        }
    }
    impl Drop for Parcacik {
        fn drop(&mut self) {
            self.cik.store(true, Ordering::SeqCst);
            if self.tid != 0 {
                let _ = unsafe { PostThreadMessageW(self.tid, WM_QUIT, WPARAM(0), LPARAM(0)) };
            }
            if let Some(t) = self.is.take() {
                let _ = t.join();
            }
        }
    }

    fn dongu(mut k: Kanca, son: Instant, cik: &AtomicBool, hazir: &SyncSender<Result<u32>>) {
        let kur = || -> Result<(PhysicalPixels, Kancalar)> {
            let px = PhysicalPixels::enter()?;
            unsafe {
                let _ = PeekMessageW(&mut MSG::default(), None, 0, 0, PM_NOREMOVE);
                let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
                if SetTimer(None, 0, YENILE_MS.min(500), None) == 0 {
                    return Err(crate::last_err("SetTimer"));
                }
            }
            Ok((px, Kancalar::kur()?))
        };
        let (_px, mut kancalar) = match kur() {
            Ok(v) => v,
            Err(e) => {
                let _ = hazir.send(Err(e));
                return;
            }
        };
        k.kilit.acik = sistemde_buyuk().unwrap_or(false);
        KANCA.with(|s| *s.borrow_mut() = Some(k));
        let _ = hazir.send(Ok(unsafe { GetCurrentThreadId() }));
        let mut kuruldu = Instant::now();
        let mut m = MSG::default();
        while unsafe { GetMessageW(&mut m, None, 0, 0) }.0 > 0 {
            let mut bitti = false;
            ile(|s| bitti = s.bitti);
            if bitti || cik.load(Ordering::SeqCst) || Instant::now() >= son {
                return;
            }
            if kuruldu.elapsed() >= Duration::from_millis(YENILE_MS.into()) {
                // Once yenisi: arada kancasiz kalinmaz. Ileti cekilmedigi icin olay iki kez de gelmez.
                match Kancalar::kur() {
                    Ok(y) => drop(std::mem::replace(&mut kancalar, y)),
                    Err(_) => return,
                }
                if let Some(b) = sistemde_buyuk() {
                    ile(|s| s.kilit.esitle(b));
                }
                kuruldu = Instant::now();
            }
        }
    }

    pub(super) fn duzenden(t: &HamTus, b: Basili) -> std::result::Result<String, char> {
        let mut durum = [0u8; 256];
        for (var, vk) in [(b.shift, VK_SHIFT), (b.ctrl, VK_CONTROL), (b.alt, VK_MENU), (b.altgr, VK_RMENU)] {
            if var {
                durum[usize::from(vk.0)] = 0x80;
            }
        }
        durum[usize::from(VK_CAPITAL.0)] = u8::from(b.buyuk_kilit);
        let mut buf = [0u16; 8];
        // 4: cekirdekteki olu tus durumuna dokunma, yoksa kullanicinin yazdigi harf bozulur.
        let n = unsafe { ToUnicodeEx(u32::from(t.vk), t.tarama, &durum, &mut buf, 4, HKL(t.duzen as *mut _)) };
        if n < 0 {
            return Err(char::from_u32(u32::from(buf[0])).unwrap_or('^'));
        }
        Ok(String::from_utf16_lossy(&buf[..(n as usize).min(buf.len())]))
    }

    pub fn pencere_sinifi(h: isize) -> String {
        let mut b = [0u16; 256];
        let n = unsafe { GetClassNameW(HWND(h as *mut _), &mut b) };
        String::from_utf16_lossy(&b[..n.max(0) as usize])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const YOK: Basili = Basili { shift: false, ctrl: false, alt: false, win: false, altgr: false, buyuk_kilit: false };
    const SHIFT: Basili = Basili { shift: true, ..YOK };
    const CTRL: Basili = Basili { ctrl: true, ..YOK };
    const ALTGR: Basili = Basili { ctrl: true, alt: true, altgr: true, ..YOK };

    /// Turkce Q'nun ilgili parcasi; gercek duzene bagli degil.
    fn trq(t: &HamTus, b: Basili) -> std::result::Result<String, char> {
        let s = match (t.vk, b.shift, b.alt) {
            (0x33, true, _) => return Err('^'),
            (0xBA, _, true) => return Err('´'),
            (0x51, _, true) => "@",
            (_, _, true) => "",
            (0x49, false, _) => "ı",
            (0x49, true, _) => "I",
            (0xDE, false, _) => "i",
            (0xDE, true, _) => "İ",
            (0xBA, false, _) => "ş",
            (0x20, ..) => " ",
            (0x41, false, _) => "a",
            (0x51, false, _) => "q",
            _ => "",
        };
        Ok(s.into())
    }
    fn tus(c: &mut Cevirici, vk: u16, basili: Basili) -> String {
        match c.cevir_ile(&HamTus { vk, tarama: 0, basili, duzen: 0 }, &trq) {
            Cozum::Yazi(s) => format!("yazi {s}"),
            Cozum::Geri => "geri".into(),
            Cozum::Kisayol(s) => s,
            Cozum::Taninmadi => "?".into(),
            Cozum::Yok => "-".into(),
        }
    }

    #[test]
    fn turkce_harf_isaret_ve_kisayol() {
        let c = &mut Cevirici::default();
        for (vk, b, ne) in [
            (0x49, YOK, "yazi ı"),
            (0xDE, YOK, "yazi i"),
            (0xDE, SHIFT, "yazi İ"),
            (0x51, ALTGR, "yazi @"),
            (0x51, CTRL, "ctrl+q"),
            (0x49, CTRL, "ctrl+i"),
            (0xBA, CTRL, "ctrl+ş"),
            // ASCII "i" veren OEM tusu "ctrl+i" diye kaydedilemez.
            (0xDE, CTRL, "?"),
            (0x20, YOK, "yazi  "),
            (0x20, ALTGR, "ctrl+alt+space"),
            (0x0D, YOK, "enter"),
            (0x09, SHIFT, "shift+tab"),
            (0x08, YOK, "geri"),
            (0x08, CTRL, "ctrl+backspace"),
            (0x27, YOK, "right"),
            (0x73, Basili { alt: true, ..YOK }, "alt+f4"),
            (0x61, Basili { alt: true, ..YOK }, "?"),
            (0xAF, YOK, "-"),
            (0xA0, SHIFT, "-"),
        ] {
            assert_eq!(tus(c, vk, b), ne, "{vk:#x} {b:?}");
        }
    }

    #[test]
    fn olu_tuslar() {
        let c = &mut Cevirici::default();
        assert_eq!(tus(c, 0x33, SHIFT), "-");
        assert_eq!(tus(c, 0x41, YOK), "yazi â");
        assert_eq!(tus(c, 0xBA, ALTGR), "-");
        assert_eq!(tus(c, 0x51, YOK), "yazi ´q", "birlesmeyen harfte ikisi de yazilir");
        assert_eq!(tus(c, 0x33, SHIFT), "-");
        assert_eq!(tus(c, 0x20, YOK), "yazi ^");
        assert_eq!((tus(c, 0x33, SHIFT), tus(c, 0x33, SHIFT)), ("-".into(), "yazi ^^".into()));
        assert_eq!((tus(c, 0x33, SHIFT), tus(c, 0x08, YOK), tus(c, 0x41, YOK)), ("-".into(), "-".into(), "yazi a".into()));
    }

    #[test]
    fn odagi_tasiyan_tuslar() {
        for (vk, b, var) in [(0x09, YOK, true), (0x0D, YOK, true), (0x41, YOK, false), (0x41, CTRL, true), (0x51, ALTGR, false), (0x27, YOK, false), (0x70, YOK, true), (0x20, ALTGR, true)] {
            assert_eq!(tus_odak_tasir(vk, b), var, "{vk:#x}");
        }
    }

    #[test]
    fn buyuk_harf_kilidi_olaylardan_izlenir() {
        let mut k = BuyukKilit::default();
        for asagi in [true, true, true, false] {
            k.olay(asagi);
        }
        assert!(k.acik, "basili tutmak bir kez degistirir");
        k.esitle(false);
        assert!(k.acik, "yeni basista bayat sistem durumu alinmaz");
        k.olay(true);
        k.olay(false);
        assert!(!k.acik);
        k.son = Instant::now().checked_sub(Duration::from_secs(2));
        k.esitle(true);
        assert!(k.acik, "kacirilan basis sonradan duzelir");
    }

    /// Suresi dolan kanca kuyrugu kapatir ama kayip saymaz.
    #[cfg(windows)]
    #[test]
    fn suresi_dolan_kanca_kayip_degildir() {
        let (tx, rx) = std::sync::mpsc::sync_channel(4096);
        let k = Kayitci::baslat(tx, Duration::from_millis(1)).unwrap();
        while rx.recv_timeout(Duration::from_secs(5)).is_ok() {}
        assert!(matches!(rx.try_recv(), Err(std::sync::mpsc::TryRecvError::Disconnected)));
        assert!(!k.durum().kayip());
    }

    // Kancalar gercekten kurulur ama girdi gonderilmez.
    #[cfg(windows)]
    #[test]
    fn kanca_baslar_ve_birakilinca_biter() {
        let (tx, rx) = std::sync::mpsc::sync_channel(4);
        let k = Kayitci::baslat(tx, Duration::from_secs(60)).unwrap();
        let d = k.durum();
        drop(k);
        assert!(!d.kayip(), "istenen kapanis kayip sayilmaz");
        while rx.try_recv().is_ok() {}
        assert!(matches!(rx.try_recv(), Err(std::sync::mpsc::TryRecvError::Disconnected)), "gonderen birakilmali");
    }

    /// Bu bilgisayardaki gercek duzen: ceviri harf verir ve olu tus durumunu bozmaz.
    #[cfg(windows)]
    #[test]
    fn gercek_duzenle_ceviri() {
        use windows::Win32::UI::Input::KeyboardAndMouse::GetKeyboardLayout;
        let duzen = unsafe { GetKeyboardLayout(0) }.0 as isize;
        let t = |vk, basili| HamTus { vk, tarama: 0, basili, duzen };
        assert!(matches!(Cevirici::default().cevir(&t(0x35, YOK)), Cozum::Yazi(s) if s == "5"));
        assert!(matches!(Cevirici::default().cevir(&t(0x53, CTRL)), Cozum::Kisayol(s) if s == "ctrl+s"));
    }
}
