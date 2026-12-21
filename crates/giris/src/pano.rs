//! Metni pano uzerinden vermek: icerik gecikmeli sunulur (WM_RENDERFORMAT), yalniz hedef isteyince
//! verilir, sonra kullanicinin panosu geri konur. Pencere ve bekleme ayri parcaciktadir; cagiran
//! hangi yoldan cikarsa ciksin (hata, durdurma, panik) parcacik panoyu geri koyar.
use std::cell::RefCell;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const CF_TEXT: u32 = 1;
const CF_BITMAP: u32 = 2;
const CF_OEMTEXT: u32 = 7;
const CF_DIB: u32 = 8;
const CF_PALETTE: u32 = 9;
const CF_UNICODETEXT: u32 = 13;
const CF_LOCALE: u32 = 16;
const CF_DIBV5: u32 = 17;
const REGISTERED: u32 = 0xC000;

/// Pano gecmisine, buluta ve pano izleyicilerine "bunu alma" isaretleri (hepsi DWORD 0).
const HISTORY: &str = "CanIncludeInClipboardHistory";
const CLOUD: &str = "CanUploadToCloudClipboard";
const MONITORS: &str = "ExcludeClipboardContentFromMonitorProcessing";

/// Bundan buyuk pano icerigine dokunulmaz.
const MAX_SAVED: usize = 32 << 20;
/// Parcacigin panoyu kaydedip hazir olmasi icin taninan sure.
const PREPARE: Duration = Duration::from_millis(500);
/// Tuslar gittikten sonra hedefin metni istemesi icin taninan sure.
pub(crate) const RENDER_WAIT: Duration = Duration::from_millis(1500);
/// Hedef metni aldiktan sonra ikinci kez okuyabilir; hemen geri konursa eski panoyu gorur.
const MARGIN: Duration = Duration::from_millis(100);
/// Isteyenin kim oldugu bilinmiyorsa (OpenClipboard(NULL)) pay daha uzundur.
const MARGIN_UNKNOWN: Duration = Duration::from_millis(400);
/// Pano baska programda acik kalirsa geri koyma bu sure boyunca denenir.
const RESTORE_TRY: Duration = Duration::from_secs(30);
/// Cagiran geri konmayi en cok bu kadar bekler.
const FINISH_WAIT: Duration = Duration::from_secs(3);

/// Metin sunan; `None`: pano guvenle kullanilamaz, dokunulmadi.
pub(crate) trait Board: Send + Sync {
    fn offer(&self, text: &str) -> Option<Box<dyn Offer>>;
}
/// Birakilinca (Drop) kullanicinin panosu geri konur.
pub(crate) trait Offer {
    /// Bundan sonra `pids` surecleri metni alabilir; yapistirma tusundan hemen once cagrilir.
    fn arm(&self, pids: Vec<u32>);
    /// Tus gitmedi: hedef bir sey istemeyecek, beklemeden geri konabilir.
    fn disarm(&self);
    /// Artik metin verilmez; hedefin istegi yine beklenir ki eski panoyu yapistirmasin.
    fn cancel(&self);
    /// Hedef panoyu okudu mu.
    fn requested(&self) -> bool;
}

// ---- Saf karar mantigi ----

/// Pano islemleri. `open` ile `close` arasinda baska program panoyu degistiremez.
trait Clip {
    fn open(&self) -> bool;
    fn close(&self);
    /// Pano hala bizim koydugumuz icerikte mi (baskasi kopyaladiysa sahip degisir).
    fn mine(&self) -> bool;
    /// Siradaki bicimler ve adlari; `None`: sahibi yanit vermiyor ya da baska bir sunumumuz.
    fn formats(&self) -> Option<Vec<(u32, String)>>;
    fn get(&self, format: u32, max: usize) -> Option<Vec<u8>>;
    fn empty(&self) -> bool;
    fn set(&self, format: u32, data: &[u8]) -> bool;
    fn set_delayed_text(&self) -> bool;
    fn register(&self, name: &str) -> u32;
}

/// Saklanacak bicimler; birebir geri konamayacak bir sey varsa `None`.
fn plan(formats: &[(u32, String)]) -> Option<Vec<u32>> {
    // Windows once konan bicimi, sonra ondan urettiklerini siralar.
    let first = |of: &[u32]| formats.iter().map(|f| f.0).find(|f| of.contains(f));
    let unicode = first(&[CF_UNICODETEXT]).is_some();
    let dib = matches!(first(&[CF_BITMAP, CF_DIB, CF_DIBV5]), Some(CF_DIB | CF_DIBV5));
    let mut keep = Vec::new();
    for (f, name) in formats {
        match *f {
            CF_TEXT | CF_OEMTEXT if unicode => {}
            CF_BITMAP | CF_PALETTE if dib => {}
            CF_UNICODETEXT | CF_LOCALE | CF_DIB | CF_DIBV5 => keep.push(*f),
            // Eski sahibin pencere tutamaci; icerik degildir.
            f if f >= REGISTERED && name == "DataObject" => {}
            f if f >= REGISTERED && !object(name) => keep.push(f),
            // GDI tutamaclari, dosyalar, sahibinin cizdigi ya da ozel bicimler.
            _ => return None,
        }
    }
    Some(keep)
}

/// HGLOBAL disinda (IStream/IStorage) ya da canli bir nesneye bagli OLE bicimleri.
fn object(name: &str) -> bool {
    name.is_empty()
        || ["Embed", "Link Source", "Object Descriptor", "ObjectLink", "OwnerLink", "FileContents", "FileGroupDescriptor"]
            .iter()
            .any(|p| name.starts_with(p))
        || name == "Native"
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Restore {
    Done,
    UserCopied,
    Busy,
}

/// Kullanicinin saklanan panosu. Her cikista geri konur.
struct Session<C: Clip> {
    clip: C,
    saved: Vec<(u32, Vec<u8>)>,
    open: bool,
}

impl<C: Clip> Session<C> {
    /// Panoyu saklar ve sunumu yerine koyar. `commit` bosaltmadan hemen once sorulur.
    fn take(clip: C, commit: impl FnOnce() -> bool) -> Option<Self> {
        if !clip.open() {
            return None;
        }
        let mut s = match Self::save(&clip) {
            Some(saved) if commit() => Session { clip, saved, open: true },
            _ => {
                clip.close();
                return None;
            }
        };
        // Once gecmis ve izleyici isaretleri, sonra metin.
        let ok = s.clip.empty()
            && [MONITORS, HISTORY, CLOUD].iter().all(|n| s.clip.set(s.clip.register(n), &[0; 4]))
            && s.clip.set_delayed_text();
        if !ok {
            s.open = !s.put_back(); // geri konamadiysa Drop yeniden dener
            s.clip.close();
            return None;
        }
        s.clip.close();
        Some(s)
    }

    fn save(clip: &C) -> Option<Vec<(u32, Vec<u8>)>> {
        let mut left = MAX_SAVED;
        plan(&clip.formats()?)?
            .into_iter()
            .map(|f| {
                let data = clip.get(f, left)?;
                left -= data.len();
                Some((f, data))
            })
            .collect()
    }

    fn put_back(&self) -> bool {
        if !self.clip.empty() {
            return false;
        }
        let ok = self.saved.iter().all(|(f, d)| self.clip.set(*f, d));
        if ok && !self.saved.is_empty() {
            // Geri koyma, gecmise ikinci kez yazilmasin.
            for n in [HISTORY, CLOUD] {
                let f = self.clip.register(n);
                if !self.saved.iter().any(|s| s.0 == f) {
                    self.clip.set(f, &[0; 4]);
                }
            }
        }
        ok
    }

    fn restore(&mut self) -> Restore {
        if !self.open {
            return Restore::Done;
        }
        if !self.clip.open() {
            return Restore::Busy;
        }
        // Pano acikken bakilir: denetim ile yazma arasina kopyalama giremez.
        let r = match self.clip.mine() {
            false => Restore::UserCopied,
            true if self.put_back() => Restore::Done,
            true => Restore::Busy,
        };
        self.clip.close();
        self.open = r == Restore::Busy;
        r
    }
}

impl<C: Clip> Drop for Session<C> {
    fn drop(&mut self) {
        for _ in 0..50 {
            if self.restore() != Restore::Busy {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

/// Cagiranla pano parcacigi arasindaki durum.
#[derive(Debug, Default)]
struct Flow {
    /// Some(true): pano bizde, Some(false): dokunulmadi.
    ready: Option<bool>,
    /// Cagiran beklemekten vazgecti / parcacik panoyu bosaltmaya karar verdi.
    abandoned: bool,
    committed: bool,
    armed: Option<(Instant, Vec<u32>)>,
    cancelled: bool,
    /// Hedefin istegi ve sonrasinda beklenecek sure.
    requested: Option<(Instant, Duration)>,
    finish: bool,
    done: bool,
}
impl Flow {
    /// Metin istendi; true ise verilir. Tuslardan onceki ve yabanci (pano yoneticisi) istekler
    /// reddedilir: bicim gecikmeli kalir, hedefin istegi yine bize gelir.
    fn ask(&mut self, opener: Option<u32>, now: Instant) -> bool {
        let Some((_, pids)) = &self.armed else { return false };
        if opener.is_some_and(|p| !pids.contains(&p)) {
            return false;
        }
        let margin = if opener.is_some() { MARGIN } else { MARGIN_UNKNOWN };
        self.requested = Some((now, margin));
        !self.cancelled
    }

    /// Geri koymaya kalan sure; `None`: cagiran daha bitirmedi.
    fn restore_in(&self, now: Instant) -> Option<Duration> {
        let due = match (&self.armed, self.requested) {
            _ if !self.finish => return None,
            (_, Some((at, margin))) => at + margin,
            // Tus gitti ama istek gelmedi: erken geri konursa hedef eski panoyu yapistirir.
            (Some((at, _)), None) => *at + RENDER_WAIT,
            (None, None) => now,
        };
        Some(due.saturating_duration_since(now))
    }
}

// ---- Windows ----

struct Shared {
    flow: Mutex<Flow>,
    change: Condvar,
}
impl Shared {
    fn flow(&self) -> MutexGuard<'_, Flow> {
        self.flow.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn update<T>(&self, f: impl FnOnce(&mut Flow) -> T) -> T {
        let r = f(&mut self.flow());
        self.change.notify_all();
        r
    }
    fn wait(&self, max: Duration, until: impl Fn(&Flow) -> bool) -> MutexGuard<'_, Flow> {
        self.change.wait_timeout_while(self.flow(), max, |f| !until(f)).unwrap_or_else(|e| e.into_inner()).0
    }
}

pub(crate) struct WinBoard;
impl Board for WinBoard {
    fn offer(&self, text: &str) -> Option<Box<dyn Offer>> {
        let shared = Arc::new(Shared { flow: Mutex::default(), change: Condvar::new() });
        let (theirs, text) = (shared.clone(), text.to_owned());
        std::thread::Builder::new().name("giris-pano".into()).spawn(move || serve(theirs, text)).ok()?;
        // Buradan sonra her cikis WinOffer'in Drop'undan gecer.
        let offer = WinOffer(shared);
        let mut f = offer.0.wait(PREPARE, |f| f.ready.is_some());
        if f.committed && f.ready.is_none() {
            drop(f);
            f = offer.0.wait(FINISH_WAIT, |f| f.ready.is_some());
        }
        if f.ready == Some(true) {
            drop(f);
            return Some(Box::new(offer));
        }
        f.abandoned = true;
        f.done |= !f.committed; // takilan parcacik panoya dokunmadan cikacak; bekleme
        drop(f);
        None
    }
}

struct WinOffer(Arc<Shared>);
impl Offer for WinOffer {
    fn arm(&self, pids: Vec<u32>) {
        self.0.update(|f| f.armed = Some((Instant::now(), pids)));
    }
    fn disarm(&self) {
        self.0.update(|f| f.armed = None);
    }
    fn cancel(&self) {
        self.0.update(|f| f.cancelled = true);
    }
    fn requested(&self) -> bool {
        self.0.flow().requested.is_some()
    }
}
impl Drop for WinOffer {
    fn drop(&mut self) {
        self.0.update(|f| f.finish = true);
        drop(self.0.wait(FINISH_WAIT, |f| f.done));
    }
}

const CLASS: PCWSTR = w!("GirisPano");
const CLASS_NAME: &str = "GirisPano";

thread_local! {
    static OFFER: RefCell<Option<(Arc<Shared>, String)>> = const { RefCell::new(None) };
}

unsafe extern "system" fn window(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        WM_RENDERFORMAT if wp.0 as u32 == CF_UNICODETEXT => {
            OFFER.with(|o| {
                if let Ok(o) = o.try_borrow() {
                    if let Some((shared, text)) = o.as_ref() {
                        // Panoyu acmis olan pencere, isteyendir.
                        let opener = GetOpenClipboardWindow().ok().map(pid_of).filter(|p| *p != 0);
                        // Veri, istek bildirilmeden once yerinde olsun.
                        let mut f = shared.flow();
                        if f.ask(opener, Instant::now()) {
                            let bytes: Vec<u8> = text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
                            if !put(CF_UNICODETEXT, &bytes) {
                                f.requested = None;
                            }
                        }
                        shared.change.notify_all();
                    }
                }
            });
            LRESULT(0)
        }
        // Pencere kapanirken metin panoda birakilmaz.
        WM_RENDERFORMAT | WM_RENDERALLFORMATS => LRESULT(0),
        _ => DefWindowProcW(h, m, wp, lp),
    }
}

fn pid_of(h: HWND) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    pid
}
pub(crate) fn class_of(h: HWND) -> String {
    let mut b = [0u16; 128];
    let n = unsafe { GetClassNameW(h, &mut b) }.max(0) as usize;
    String::from_utf16_lossy(&b[..n])
}

/// Pano acikken (veya WM_RENDERFORMAT icinde) bir bicim koyar.
fn put(format: u32, data: &[u8]) -> bool {
    unsafe {
        let Ok(mem) = GlobalAlloc(GMEM_MOVEABLE, data.len().max(1)) else { return false };
        let p = GlobalLock(mem);
        if !p.is_null() {
            std::ptr::copy_nonoverlapping(data.as_ptr(), p.cast(), data.len());
            let _ = GlobalUnlock(mem);
            if SetClipboardData(format, HANDLE(mem.0)).is_ok() {
                return true; // bellek artik Windows'un
            }
        }
        let _ = GlobalFree(mem);
        false
    }
}

struct WinClip(HWND);
impl WinClip {
    fn new() -> Option<Self> {
        unsafe {
            let module = GetModuleHandleW(None).ok()?;
            let wc = WNDCLASSW { lpfnWndProc: Some(window), hInstance: module.into(), lpszClassName: CLASS, ..Default::default() };
            RegisterClassW(&wc); // ikinci kayit basarisiz olur, sinif zaten vardir
            CreateWindowExW(WINDOW_EX_STYLE(0), CLASS, None, WINDOW_STYLE(0), 0, 0, 0, 0, HWND_MESSAGE, None, module, None)
                .ok()
                .map(WinClip)
        }
    }
}
impl Drop for WinClip {
    fn drop(&mut self) {
        unsafe { let _ = DestroyWindow(self.0); }
    }
}
impl Clip for WinClip {
    fn open(&self) -> bool {
        (0..10).any(|i| {
            if i > 0 {
                std::thread::sleep(Duration::from_millis(5));
            }
            unsafe { OpenClipboard(self.0) }.is_ok()
        })
    }
    fn close(&self) {
        unsafe { let _ = CloseClipboard(); }
    }
    fn mine(&self) -> bool {
        unsafe { GetClipboardOwner() }.is_ok_and(|o| o == self.0)
    }
    fn formats(&self) -> Option<Vec<(u32, String)>> {
        unsafe {
            if let Ok(owner) = GetClipboardOwner() {
                if IsHungAppWindow(owner).as_bool() || class_of(owner) == CLASS_NAME {
                    return None;
                }
            }
            let mut all = Vec::new();
            let mut f = 0;
            loop {
                SetLastError(ERROR_SUCCESS);
                f = EnumClipboardFormats(f);
                if f == 0 {
                    return (GetLastError() == ERROR_SUCCESS).then_some(all);
                }
                let mut b = [0u16; 256];
                let n = GetClipboardFormatNameW(f, &mut b).max(0) as usize;
                all.push((f, String::from_utf16_lossy(&b[..n])));
            }
        }
    }
    fn get(&self, format: u32, max: usize) -> Option<Vec<u8>> {
        unsafe {
            let mem = HGLOBAL(GetClipboardData(format).ok()?.0);
            let n = GlobalSize(mem);
            if n == 0 || n > max {
                return None;
            }
            let p = GlobalLock(mem);
            if p.is_null() {
                return None;
            }
            let data = std::slice::from_raw_parts(p.cast::<u8>(), n).to_vec();
            let _ = GlobalUnlock(mem);
            Some(data)
        }
    }
    fn empty(&self) -> bool {
        unsafe { EmptyClipboard() }.is_ok()
    }
    fn set(&self, format: u32, data: &[u8]) -> bool {
        format != 0 && put(format, data)
    }
    fn set_delayed_text(&self) -> bool {
        unsafe {
            // Bos tutamac basarida da bos doner; basariyi bicimin varligi gosterir.
            let _ = SetClipboardData(CF_UNICODETEXT, HANDLE::default());
            IsClipboardFormatAvailable(CF_UNICODETEXT).is_ok()
        }
    }
    fn register(&self, name: &str) -> u32 {
        let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
        unsafe { RegisterClipboardFormatW(PCWSTR(wide.as_ptr())) }
    }
}

/// Gelen mesajlari (WM_RENDERFORMAT dahil) en cok `max` boyunca bekleyip isler.
fn pump(max: Duration) {
    unsafe {
        let ms = max.as_millis().min(10) as u32;
        MsgWaitForMultipleObjects(None, false, ms, QS_ALLINPUT);
        let mut m = MSG::default();
        while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
            DispatchMessageW(&m);
        }
    }
}

/// Pano parcacigi.
fn serve(shared: Arc<Shared>, text: String) {
    /// Panik dahil her cikista cagiranin beklemesini bitirir; Session'dan sonra birakilir.
    struct Done(Arc<Shared>);
    impl Drop for Done {
        fn drop(&mut self) {
            self.0.update(|f| {
                f.ready.get_or_insert(false);
                f.done = true;
            });
        }
    }
    let _done = Done(shared.clone());
    let Some(clip) = WinClip::new() else { return };
    OFFER.with(|o| *o.borrow_mut() = Some((shared.clone(), text)));
    // Karar kilit altinda verilir: cagiran vazgectiyse panoya dokunulmaz.
    let commit = || shared.update(|f| {
        f.committed = !f.abandoned;
        f.committed
    });
    let Some(mut session) = Session::take(clip, commit) else { return };
    shared.update(|f| f.ready = Some(true));
    loop {
        let left = shared.flow().restore_in(Instant::now());
        match left {
            Some(Duration::ZERO) => break,
            left => pump(left.unwrap_or(Duration::MAX)),
        }
    }
    let end = Instant::now() + RESTORE_TRY;
    while session.restore() == Restore::Busy && Instant::now() < end {
        pump(Duration::from_millis(10));
    }
}

/// Bellekteki sahte pano: gercek Session ve Flow mantigi, Windows'a dokunmadan calisir.
#[cfg(test)]
pub(crate) mod sahte {
    use super::*;

    const NAMES: [&str; 4] = [MONITORS, HISTORY, CLOUD, "HTML Format"];

    #[derive(Default)]
    pub(crate) struct Pano {
        pub content: Vec<(u32, Vec<u8>)>,
        ours: Option<(String, Arc<Mutex<Flow>>)>,
        /// Bu kadar sonraki `set` cagrisi basarisiz olur.
        pub fail_sets: usize,
        pub busy: bool,
    }
    #[derive(Clone, Default)]
    pub(crate) struct Board(pub Arc<Mutex<Pano>>);
    impl Board {
        pub(crate) fn with_text(t: &str) -> Self {
            let b = Board::default();
            b.user_copies(t);
            b
        }
        pub(crate) fn lock(&self) -> MutexGuard<'_, Pano> {
            self.0.lock().unwrap_or_else(|e| e.into_inner())
        }
        pub(crate) fn user_copies(&self, t: &str) {
            let mut p = self.lock();
            p.ours = None;
            p.content = vec![(CF_UNICODETEXT, t.as_bytes().to_vec())];
        }
        /// `pid` sureci panodaki metni okur.
        pub(crate) fn read(&self, pid: Option<u32>) -> Option<String> {
            let p = self.lock();
            if let Some((text, flow)) = &p.ours {
                return flow.lock().unwrap().ask(pid, Instant::now()).then(|| text.clone());
            }
            p.content.iter().find(|c| c.0 == CF_UNICODETEXT).map(|c| String::from_utf8(c.1.clone()).unwrap())
        }
        /// Kullanicinin metni yerinde ve sunumumuz kalkmis mi.
        pub(crate) fn user_text(&self) -> Option<String> {
            let ours = self.lock().ours.is_some();
            if ours { None } else { self.read(None) }
        }
    }

    pub(super) struct Clip {
        board: Board,
        text: String,
        flow: Arc<Mutex<Flow>>,
    }
    impl Clip {
        pub(super) fn new(board: &Board, text: &str) -> Self {
            Clip { board: board.clone(), text: text.into(), flow: Arc::default() }
        }
    }
    impl super::Clip for Clip {
        fn open(&self) -> bool {
            !self.board.lock().busy
        }
        fn close(&self) {}
        fn mine(&self) -> bool {
            self.board.lock().ours.is_some()
        }
        fn formats(&self) -> Option<Vec<(u32, String)>> {
            let name = |f: u32| f.checked_sub(REGISTERED).map_or("", |i| NAMES[i as usize]).to_string();
            Some(self.board.lock().content.iter().map(|c| (c.0, name(c.0))).collect())
        }
        fn get(&self, format: u32, max: usize) -> Option<Vec<u8>> {
            let p = self.board.lock();
            let d = &p.content.iter().find(|c| c.0 == format)?.1;
            (!d.is_empty() && d.len() <= max).then(|| d.clone())
        }
        fn empty(&self) -> bool {
            let mut p = self.board.lock();
            p.content.clear();
            p.ours = Some((String::new(), self.flow.clone()));
            true
        }
        fn set(&self, format: u32, data: &[u8]) -> bool {
            let mut p = self.board.lock();
            if p.fail_sets > 0 {
                p.fail_sets -= 1;
                return false;
            }
            p.content.push((format, data.to_vec()));
            true
        }
        fn set_delayed_text(&self) -> bool {
            let mut p = self.board.lock();
            p.content.push((CF_UNICODETEXT, vec![]));
            p.ours = Some((self.text.clone(), self.flow.clone()));
            true
        }
        fn register(&self, name: &str) -> u32 {
            REGISTERED + NAMES.iter().position(|n| *n == name).unwrap() as u32
        }
    }

    struct Sunum {
        session: Option<Session<Clip>>,
        board: Board,
        flow: Arc<Mutex<Flow>>,
    }
    impl super::Board for Board {
        fn offer(&self, text: &str) -> Option<Box<dyn Offer>> {
            let clip = Clip::new(self, text);
            let flow = clip.flow.clone();
            Some(Box::new(Sunum { session: Some(Session::take(clip, || true)?), board: self.clone(), flow }))
        }
    }
    impl Offer for Sunum {
        fn arm(&self, pids: Vec<u32>) {
            self.flow.lock().unwrap().armed = Some((Instant::now(), pids));
        }
        fn disarm(&self) {
            self.flow.lock().unwrap().armed = None;
        }
        fn cancel(&self) {
            self.flow.lock().unwrap().cancelled = true;
        }
        fn requested(&self) -> bool {
            self.flow.lock().unwrap().requested.is_some()
        }
    }
    impl Drop for Sunum {
        fn drop(&mut self) {
            drop(self.session.take());
            let mut p = self.board.lock();
            if p.content.iter().any(|c| c.0 == CF_UNICODETEXT && !c.1.is_empty()) {
                p.ours = None; // sunum bitti; icerik artik kullanicinin
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(list: &[(u32, &str)]) -> Vec<(u32, String)> {
        list.iter().map(|(n, s)| (*n, s.to_string())).collect()
    }

    #[test]
    fn saklanacak_bicimler() {
        let text = [(13, ""), (16, ""), (1, ""), (7, "")];
        assert_eq!(plan(&f(&text)), Some(vec![13, 16]));
        assert_eq!(plan(&[]), Some(vec![]), "bos pano");
        let web = [(0xC001, "HTML Format"), (13, ""), (0xC002, "DataObject"), (0xC003, "Ole Private Data")];
        assert_eq!(plan(&f(&web)), Some(vec![0xC001, 13, 0xC003]));
        assert_eq!(plan(&f(&[(8, ""), (2, ""), (17, "")])), Some(vec![8, 17]), "DIB asil, bitmap turetilmis");
    }

    #[test]
    fn guvensiz_bicimde_panoya_dokunulmaz() {
        for bad in [
            (2, ""), (3, ""), (14, ""), (15, ""), (0x80, ""), (0x82, ""), (0x210, ""), (0x310, ""),
            (0xC001, "Embed Source"), (0xC001, "FileGroupDescriptorW"), (0xC001, "Object Descriptor"), (0xC001, ""),
        ] {
            assert_eq!(plan(&f(&[(13, ""), bad])), None, "{bad:?}");
        }
        for content in [vec![(13, b"a".to_vec()), (14, vec![1])], vec![(13, vec![])], vec![(13, vec![0; MAX_SAVED + 1])]] {
            let b = sahte::Board::default();
            b.lock().content = content.clone();
            assert!(b.offer("x").is_none());
            assert!(b.lock().content == content, "icerik degismedi");
        }
    }

    #[test]
    fn sunum_gecmisten_gizlenir_ve_sonra_geri_konur() {
        let b = sahte::Board::with_text("eski");
        b.lock().content.push((0xC003, b"<b>".to_vec()));
        let o = b.offer("yeni").unwrap();
        let now: Vec<u32> = b.lock().content.iter().map(|c| c.0).collect();
        assert_eq!(now, [0xC000, 0xC001, 0xC002, 13], "isaretler metinden once");
        drop(o);
        assert_eq!(b.user_text().as_deref(), Some("eski"));
        assert!(b.lock().content.contains(&(0xC003, b"<b>".to_vec())));
    }

    #[test]
    fn kullanici_kopyaladiysa_onunki_kalir() {
        let b = sahte::Board::with_text("eski");
        let o = b.offer("yeni").unwrap();
        b.user_copies("kullanicinin");
        drop(o);
        assert_eq!(b.user_text().as_deref(), Some("kullanicinin"));
    }

    #[test]
    fn yarim_kalan_sunum_ve_mesgul_pano() {
        let b = sahte::Board::with_text("eski");
        b.lock().fail_sets = 1;
        assert!(b.offer("yeni").is_none());
        assert_eq!(b.lock().content[0], (13, b"eski".to_vec()));
        let b = sahte::Board::with_text("eski");
        b.lock().busy = true;
        assert!(b.offer("yeni").is_none());
        // Geri koyarken mesgul: vazgecilmez, sonra basarir.
        let b = sahte::Board::with_text("eski");
        let mut s = Session::take(sahte::Clip::new(&b, "yeni"), || true).unwrap();
        b.lock().busy = true;
        assert_eq!(s.restore(), Restore::Busy);
        b.lock().busy = false;
        b.lock().fail_sets = 1;
        assert_eq!(s.restore(), Restore::Busy, "yazma hatasi");
        assert_eq!(s.restore(), Restore::Done);
        assert_eq!(b.lock().content[0], (13, b"eski".to_vec()));
        // Cagiran vazgectiyse bosaltilmaz.
        let b = sahte::Board::with_text("eski");
        assert!(Session::take(sahte::Clip::new(&b, "yeni"), || false).is_none());
        assert_eq!(b.user_text().as_deref(), Some("eski"));
    }

    #[test]
    fn metni_yalniz_hedef_tustan_sonra_alir() {
        let t = Instant::now();
        let mut x = Flow::default();
        assert!(!x.ask(Some(7), t), "tustan once kimseye verilmez");
        x.armed = Some((t, vec![7]));
        assert!(!x.ask(Some(9), t) && x.requested.is_none(), "pano yoneticisi hedef sayilmaz");
        assert!(x.ask(Some(7), t));
        x.cancelled = true;
        assert!(!x.ask(Some(7), t) && x.requested.is_some(), "durunca verilmez ama istek gorulur");
    }

    #[test]
    fn geri_koyma_zamani() {
        let t = Instant::now();
        let mut x = Flow::default();
        assert_eq!(x.restore_in(t), None);
        x.finish = true;
        assert_eq!(x.restore_in(t), Some(Duration::ZERO), "tus gitmediyse hemen");
        x.armed = Some((t, vec![7]));
        assert_eq!(x.restore_in(t), Some(RENDER_WAIT), "istek gelmediyse sinirli bekleme");
        assert_eq!(x.restore_in(t + RENDER_WAIT), Some(Duration::ZERO));
        x.ask(Some(7), t);
        assert_eq!(x.restore_in(t), Some(MARGIN));
        x.ask(None, t);
        assert_eq!(x.restore_in(t), Some(MARGIN_UNKNOWN));
    }
}
