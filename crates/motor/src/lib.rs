//! Motor: bakma ve eyleme donguleri, guvenlik siralamasi ve MCP sunucusu.
//! Windows'a dogrudan dokunmaz; her sey `Parts` icindeki arayuzlerden gecer.
mod depo;
pub mod dis;
mod eylem;
mod fren;
mod gunluk;
mod liste;
pub mod mcp;
pub mod metin;
mod terminal;
mod tipler;

pub use fren::{sorun_belirdi, GorevIzi, IzParti, Kanit, SonAdim, Tekrar};
pub use tipler::*;

use gunluk::Log;
use ortak::*;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const ELEMENT_LIMIT: usize = 150;
/// Modelin bir iki tur geriden gelen `ekran_id`si icin.
const OLDER: usize = 4;
const HISTORY: usize = 8;
const SETTLE_CAP: Duration = Duration::from_millis(400);
const SETTLE_STEP: Duration = Duration::from_millis(25);
/// Hic degisim baslamadiysa bu kadar beklenir.
const SETTLE_QUIET: Duration = Duration::from_millis(120);
pub(crate) const CANCELLED: &str = "istemci iptal etti";

pub struct Engine {
    parts: Parts,
    cfg: Config,
    log: Log,
    state: Mutex<State>,
    lists: Mutex<liste::Lists>,
    fren: Mutex<fren::Fren>,
    /// Son reddedilen soru: (gorev, metin, an).
    ret: Mutex<Option<(u64, String, Instant)>>,
    bitis: Mutex<fren::Bitis>,
    /// Ayni anda tek is: bakma ve eylem birbirine karismaz.
    run: Mutex<()>,
    busy: AtomicBool,
    ogretmen: AtomicBool,
    popups: Option<PopupFn>,
    pointer: Option<PointerFn>,
    overlay: Option<OverlayFn>,
    siradan: Option<SiradanFn>,
    tarayici: Option<Arc<dyn dis::Tarayici>>,
    mode: AtomicU8,
    /// Her kip degisiminde artar: bekleyen onay eski kipe aittir.
    mode_turn: AtomicU64,
    /// Suren isin bitmesini bekleyen kip degisimi sayisi.
    mode_waiting: AtomicUsize,
}

/// Bir arac cagrisinin basi; kullanicinin arada dokunup dokunmadigi bununla anlasilir.
pub(crate) struct AraBasi {
    epoch: u64,
    esc: u64,
    kip: u64,
}

#[derive(Default)]
struct State {
    last_id: u64,
    latest: Option<Arc<Snapshot>>,
    /// Son girdiden beri verilmis onceki bakislar, eskiden yeniye.
    older: VecDeque<Arc<Snapshot>>,
    sent: VecDeque<Sent>,
}

impl State {
    /// Masaustune girdi gitti: eski numara ve koordinatlar kullanilamaz.
    fn forget(&mut self) {
        self.latest = None;
        self.older.clear();
    }
}

/// Modele verilen son bakis; eylemler yalniz buna dayanir.
#[derive(Clone)]
pub(crate) struct Snapshot {
    id: u64,
    window: Option<WindowInfo>,
    /// Bakis aninda onde olan pencere (kendi penceremiz de olabilir).
    front: Option<isize>,
    elements: Vec<Element>,
    view: Option<View>,
    hash: Option<u64>,
    max_edge: u32,
}

#[derive(Clone)]
struct Sent {
    id: u64,
    hash: u64,
    hwnd: Option<isize>,
    view: View,
    image: bool,
}

/// Yeni bakista hangi pencere secilecek.
enum Pick {
    Exact(isize),
    Prefer(isize),
    Front,
}

pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

struct Busy<'a>(&'a AtomicBool);
impl<'a> Busy<'a> {
    fn new(b: &'a AtomicBool) -> Self {
        b.store(true, Ordering::SeqCst);
        Busy(b)
    }
}
impl Drop for Busy<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

const MODES: [Mode; 4] = [Mode::DryRun, Mode::Guide, Mode::Background, Mode::Drive];
fn code(m: Mode) -> u8 {
    MODES.iter().position(|x| *x == m).unwrap_or(0) as u8
}

fn same_owner(a: &WindowInfo, b: &WindowInfo) -> bool {
    a.pid == b.pid && a.start_time == b.start_time
}

fn exe_key(s: &str) -> String {
    let s = s.trim().to_lowercase();
    s.strip_suffix(".exe").unwrap_or(&s).to_string()
}

impl Engine {
    pub fn new(parts: Parts, cfg: Config) -> Self {
        let log = Log::open(cfg.log_path.as_deref());
        let mode = cfg.mode;
        Engine {
            parts,
            cfg,
            log,
            state: Mutex::default(),
            lists: Mutex::default(),
            fren: Mutex::default(),
            ret: Mutex::default(),
            bitis: Default::default(),
            run: Mutex::new(()),
            busy: AtomicBool::new(false),
            ogretmen: AtomicBool::new(false),
            popups: None,
            pointer: None,
            overlay: None,
            siradan: None,
            tarayici: None,
            mode: AtomicU8::new(code(mode)),
            mode_turn: AtomicU64::new(0),
            mode_waiting: AtomicUsize::new(0),
        }
    }

    /// `f(acilir, pencere)`: ilk pencere ikincisinin menusu/acilir listesi/iletisim kutusu mu?
    /// Verilmezse hedef pencerenin ustundeki her baska pencere tiklamayi engeller.
    pub fn with_popups(mut self, f: PopupFn) -> Self {
        self.popups = Some(f);
        self
    }

    /// `f(Some(..))` adimdan hemen once, `f(None)` adim bitince cagrilir.
    pub fn with_pointer(mut self, f: PointerFn) -> Self {
        self.pointer = Some(f);
        self
    }

    /// Verilmezse hicbir onay siradan sayilmaz: hepsi sorulur.
    pub fn with_siradan(mut self, f: SiradanFn) -> Self {
        self.siradan = Some(f);
        self
    }

    pub fn with_overlay(mut self, f: OverlayFn) -> Self {
        self.overlay = Some(f);
        self
    }

    /// Ekrana gorsel rehber sekilleri cizer.
    pub fn draw_overlay(&self, shapes: Vec<OverlayShape>) {
        if let Some(f) = &self.overlay {
            f(Some(shapes));
        }
    }

    /// Ekrandaki tum gorsel rehber cizimlerini temizler.
    pub fn clear_overlay(&self) {
        if let Some(f) = &self.overlay {
            f(None);
        }
    }

    /// Son bakistaki bir ogenin ekran dikdortgenini dondurur.
    pub fn element_rect(&self, no: u32) -> Option<Rect> {
        let s = lock(&self.state);
        s.latest.as_ref()?.elements.iter().find(|e| e.no == no).map(|e| e.rect)
    }

    /// Son bakistaki bir ogenin adi (degeri degil).
    pub fn element_name(&self, no: u32) -> Option<String> {
        let s = lock(&self.state);
        s.latest.as_ref()?.elements.iter().find(|e| e.no == no).map(|e| e.name.clone())
    }

    /// Son bakista degeri okunmus bir ogenin kesilmemis degeri; okunamazsa None.
    pub fn full_value(&self, no: u32) -> Option<String> {
        self.not_stopped().ok()?;
        let e = lock(&self.state).latest.as_ref()?.elements.iter().find(|e| e.no == no && !e.password && e.value.is_some()).cloned()?;
        self.parts.elements.full_value(&e).ok().flatten()
    }

    /// NOCA korumali terminal/dosya islemleri icin kip + durdurma + kesin onay (Exact-Call Approval) kapisi.
    pub fn confirm_shell(&self, title: &str, detail: &str, needs_confirm: bool, cancel: &Cancel) -> Result<()> {
        self.confirm_komut(title, detail, needs_confirm, false, cancel)
    }

    /// `siradan`: "onaysiz calis" acikken sorulmadan gecebilir mi?
    pub(crate) fn confirm_komut(&self, title: &str, detail: &str, needs_confirm: bool, siradan: bool, cancel: &Cancel) -> Result<()> {
        self.not_stopped()?;
        let turn = self.mode_turn();
        match self.mode() {
            Mode::DryRun => return Err(Error::Blocked("Deneme modunda terminal komutu çalıştırılmaz.".into())),
            Mode::Guide => return Err(Error::Blocked("Göster modunda terminal komutu çalıştırılmaz.".into())),
            Mode::Background | Mode::Drive => {}
        }
        // Tek uygulamaya baglanmis Ajan'da komut o sinirin disina cikar: salt okuyan bile sorulur.
        let tek = self.cfg.only_app.is_some();
        if needs_confirm || tek {
            let req = ConfirmRequest { title: title.into(), detail: detail.into(), needs_click: true, siradan: siradan && !tek };
            self.ask(req, cancel)?;
        }
        // Onay beklerken kip degistiyse izin eski kip icindi.
        if self.mode_turn() != turn { Err(Error::Paused) } else { Ok(()) }
    }

    pub fn ogretmen_ayarla(&self, acik: bool) {
        self.ogretmen.store(acik, std::sync::atomic::Ordering::SeqCst);
    }

    pub fn ogretmen_mi(&self) -> bool {
        self.ogretmen.load(std::sync::atomic::Ordering::SeqCst)
    }

    pub fn mode(&self) -> Mode {
        MODES[usize::from(self.mode.load(Ordering::SeqCst)).min(3)]
    }

    /// Yalniz kullanicinin fiziksel istegiyle cagrilmali. Suren is duraklatilarak kesilir;
    /// yeni kip ancak o is bitince gecerli olur, boylece bir adim iki kipte calismaz.
    /// Acik onay penceresi izin verilmeden kapanir; yoksa cevap gelene dek beklenirdi.
    pub fn set_mode(&self, m: Mode) {
        if m == self.mode() {
            return;
        }
        self.mode_turn.fetch_add(1, Ordering::SeqCst);
        self.mode_waiting.fetch_add(1, Ordering::SeqCst);
        self.parts.stop.pause();
        let _run = lock(&self.run);
        self.mode.store(code(m), Ordering::SeqCst);
        self.mode_waiting.fetch_sub(1, Ordering::SeqCst);
        self.parts.stop.clear_pause();
    }

    pub(crate) fn ara_basi(&self) -> AraBasi {
        AraBasi { epoch: self.parts.stop.epoch(), esc: self.parts.stop.esc_sayisi(), kip: self.mode_turn() }
    }

    /// Bastan beri kullanici dokundu mu? Durdurma ve kip degisimi sayilmaz.
    pub(crate) fn ara_girdi(&self, bas: &AraBasi) -> bool {
        !self.stopped() && self.mode_turn() == bas.kip && self.parts.stop.epoch() != bas.epoch
    }

    pub(crate) fn duraklamis(&self) -> bool {
        self.parts.stop.state() == GuardState::Paused
    }

    /// Kullanici elini cekene dek bekler; `false`: is birakilmali. Calisan bir is yokken cagrilir.
    pub(crate) fn el_bekle(&self, bas: &AraBasi, cancel: &Cancel) -> bool {
        self.parts.stop.el_bekle(bas.esc, self.cfg.confirm_timeout, || cancel.is_cancelled() || self.mode_changing() || self.mode_turn() != bas.kip)
    }

    pub(crate) fn mode_turn(&self) -> u64 {
        self.mode_turn.load(Ordering::SeqCst)
    }

    pub(crate) fn mode_changing(&self) -> bool {
        self.mode_waiting.load(Ordering::SeqCst) > 0
    }

    /// Hicbir isi beklemeden cevap verir.
    pub fn status(&self) -> Status {
        Status {
            mode: self.mode(),
            guard: self.parts.stop.state(),
            busy: self.busy.load(Ordering::SeqCst),
            latest_id: lock(&self.state).latest.as_ref().map(|s| s.id),
            only_app: self.cfg.only_app.clone(),
        }
    }

    /// Kapanista basili kalan tuslari birakir.
    pub fn release(&self) {
        if self.mode() == Mode::Drive {
            self.parts.input.release_all();
        }
    }

    /// Ekranlarin bolgeleri.
    pub fn monitors(&self) -> Result<Vec<Rect>> {
        self.parts.screen.monitors()
    }

    /// Gosterilebilir pencereler; `only_app` varsa yalniz onunkiler.
    pub fn windows(&self) -> Result<Vec<WindowInfo>> {
        self.not_stopped()?;
        let mut all = self.parts.desktop.windows()?;
        all.retain(|w| self.allowed(w));
        Ok(all)
    }

    pub fn observe(&self, opts: &ObserveOptions) -> Result<Observation> {
        let _run = lock(&self.run);
        let _busy = Busy::new(&self.busy);
        let pick = opts.window.map_or(Pick::Front, Pick::Exact);
        let edge = opts.max_edge.unwrap_or(self.cfg.max_edge);
        self.look(pick, opts.previous_id, opts.image, edge)
    }

    /// Modele son gosterilen koordinatlari ekrana cevirir; o bakista goruntu yoksa zaten ekran pikselidir.
    pub fn shown_to_screen(&self, r: Rect) -> Rect {
        lock(&self.state).latest.as_ref().and_then(|s| s.view).map_or(r, |v| v.from_image(r))
    }

    /// Goruntu pikselini masaustu pikseline cevirir; yalniz son girdiden beri verilmis bakislar icin.
    pub fn image_to_screen(&self, id: u64, x: i64, y: i64) -> Result<(i32, i32)> {
        let snap = self.snapshot_or_older(Some(id))?.0;
        let view = snap
            .view
            .ok_or_else(|| Error::Unsupported("bu bakista goruntu yok; no kullan".into()))?;
        view.to_screen(x, y)
            .ok_or_else(|| Error::NotFound(format!("nokta goruntunun disinda: {x},{y}")))
    }

    pub(crate) fn stopped(&self) -> bool {
        self.parts.stop.state() == GuardState::Stopped
    }

    fn not_stopped(&self) -> Result<()> {
        match self.parts.stop.state() {
            GuardState::Stopped => Err(Error::Stopped),
            _ => Ok(()),
        }
    }

    /// Kendi pencerelerimiz hicbir zaman hedef olmaz: model onay/ayar ekranina dokunamaz.
    fn allowed(&self, w: &WindowInfo) -> bool {
        w.pid != std::process::id() && self.app_ok(&w.exe)
    }

    fn app_ok(&self, exe: &str) -> bool {
        self.cfg.only_app.as_ref().is_none_or(|a| exe_key(a) == exe_key(exe))
    }

    fn snapshot(&self, id: Option<u64>) -> Result<Arc<Snapshot>> {
        let id = id.ok_or_else(|| Error::Stale("once ekrani_gor, sonra onun ekran_id degeri".into()))?;
        match &lock(&self.state).latest {
            Some(s) if s.id == id => Ok(s.clone()),
            _ => Err(Error::Stale(format!("{id} gecerli son ekran degil"))),
        }
    }

    /// Aradan girdi gecmediyse son bakis yerine onceki de kabul edilir (`true`): hedefi kesin
    /// ayni degilse `prepare` yine reddeder.
    fn snapshot_or_older(&self, id: Option<u64>) -> Result<(Arc<Snapshot>, bool)> {
        self.snapshot(id).map(|s| (s, false)).or_else(|e| {
            let st = lock(&self.state);
            let old = st.older.iter().find(|s| Some(s.id) == id);
            old.map(|s| (s.clone(), true)).ok_or(e)
        })
    }

    fn pick(&self, pick: &Pick) -> Result<Target> {
        let find = |h: isize| -> Result<Option<WindowInfo>> {
            Ok(self.parts.desktop.windows()?.into_iter().find(|w| w.hwnd == h && self.allowed(w)))
        };
        match pick {
            Pick::Exact(h) => {
                return find(*h)?
                    .map(Target::Window)
                    .ok_or_else(|| Error::NotFound("boyle izinli bir pencere yok".into()))
            }
            Pick::Prefer(h) => {
                if let Some(w) = find(*h)? {
                    return Ok(Target::Window(w));
                }
            }
            Pick::Front => {}
        }
        let front = self.parts.desktop.foreground()?;
        if let Some(w) = front.as_ref().filter(|w| self.allowed(w)) {
            return Ok(Target::Window(w.clone()));
        }
        if let Some(w) = self.parts.desktop.windows()?.into_iter().find(|w| self.allowed(w)) {
            return Ok(Target::Window(w));
        }
        if self.cfg.only_app.is_some() {
            return Err(Error::NotFound("secili uygulamanin gorunur penceresi yok".into()));
        }
        Ok(Target::Monitor(0))
    }

    fn look(&self, pick: Pick, previous: Option<u64>, image: bool, edge: u32) -> Result<Observation> {
        self.not_stopped()?;
        let start = Instant::now();
        let edge = edge.clamp(MIN_EDGE, MAX_EDGE);
        let target = self.pick(&pick)?;
        let front = self.parts.desktop.foreground().ok().flatten().map(|w| w.hwnd);
        let window = match &target {
            Target::Window(w) => Some(w.clone()),
            Target::Monitor(_) => None,
        };
        let timed = |t: Instant| t.elapsed().as_millis() as u64;
        let ((cap, capture_ms), (list, list_ms)) = std::thread::scope(|s| {
            let cap = s.spawn(|| {
                let t = Instant::now();
                let r = if image {
                    self.parts.screen.capture(&target, edge).map(|f| {
                        let v = View { region: f.region, width: f.width, height: f.height };
                        let hash = f.hash;
                        (Some(f), Some((v, hash)))
                    })
                } else {
                    self.parts.screen.capture_hash(&target).map(|h| {
                        (None, h.map(|(region, hash)| {
                            let (w, h) = sigdir(region.w.max(1) as usize, region.h.max(1) as usize, edge as usize);
                            (View { region, width: w as u32, height: h as u32 }, hash)
                        }))
                    })
                };
                (r, timed(t))
            });
            let list = s.spawn(|| {
                let t = Instant::now();
                let r = window
                    .as_ref()
                    .map_or(Ok(vec![]), |w| self.list(w));
                (r, timed(t))
            });
            (
                cap.join().unwrap_or((Err(Error::Os("ekran yakalama coktu".into())), 0)),
                list.join().unwrap_or((Err(Error::Os("oge listesi coktu".into())), 0)),
            )
        });
        self.not_stopped()?;
        // Yakalama sirasinda pencere baska surece gectiyse hicbir sey gosterme.
        if let Some(w) = &window {
            let now = self.parts.desktop.refresh(w).map_err(stale)?;
            if now.hwnd != w.hwnd || !same_owner(&now, w) || !self.allowed(&now) {
                return Err(Error::Stale("pencere bakarken degisti".into()));
            }
        }
        let mut notes = vec![];
        let listed = liste::outcome(&list);
        let list_note = window.as_ref().and_then(|_| liste::note(&list));
        let ((frame, bakis), mut elements) = match (cap, list) {
            (Err(e), Err(_)) => return Err(e),
            (f, l) => (
                f.map_err(|e| notes.push(format!("goruntu yok: {e}"))).unwrap_or((None, None)),
                l.unwrap_or_default(),
            ),
        };
        notes.extend(list_note);
        elements.truncate(ELEMENT_LIMIT);
        for e in elements.iter_mut().filter(|e| e.password) {
            e.value = None;
        }
        let (view, hash) = bakis.unzip();
        let hwnd = window.as_ref().map(|w| w.hwnd);

        let mut st = lock(&self.state);
        st.last_id += 1;
        let id = st.last_id;
        let unchanged = match (previous, hash, view) {
            (Some(p), Some(h), Some(v)) => st
                .sent
                .iter()
                .any(|s| s.id == p && s.image && s.hash == h && s.hwnd == hwnd && s.view == v),
            _ => false,
        };
        if let (Some(hash), Some(view)) = (hash, view) {
            if st.sent.len() == HISTORY {
                st.sent.pop_front();
            }
            st.sent.push_back(Sent { id, hash, hwnd, view, image: image || unchanged });
        }
        if let Some(old) = st.latest.take() {
            if st.older.len() == OLDER {
                st.older.pop_front();
            }
            st.older.push_back(old);
        }
        st.latest = Some(Arc::new(Snapshot {
            id,
            window: window.clone(),
            front,
            elements: elements.clone(),
            view,
            hash,
            max_edge: edge,
        }));
        drop(st);
        let timing = LookTiming { capture_ms, list_ms, total_ms: timed(start) };
        self.log.look(&timing, elements.len(), listed, unchanged);
        Ok(Observation {
            id,
            frame: frame.filter(|_| image && !unchanged),
            view,
            elements,
            window,
            unchanged,
            notes,
            timing,
        })
    }

    /// Arayuz durulana dek kisa yoklama; en cok SETTLE_CAP surer. `false`: sure doldu, ekran hala oynuyor.
    fn settle(&self, pick: &Pick, before: Option<(isize, u64)>, go_on: &dyn Fn() -> bool) -> bool {
        let start = Instant::now();
        let mut last = None;
        let mut moved = before.is_none();
        while start.elapsed() < SETTLE_CAP {
            std::thread::sleep(SETTLE_STEP);
            if !go_on() {
                return true;
            }
            let Ok(Target::Window(w)) = self.pick(pick) else { continue };
            let hwnd = w.hwnd;
            let Ok(Some((_, h))) = self.parts.screen.capture_hash(&Target::Window(w)) else { continue };
            let now = Some((hwnd, h));
            moved |= now != before;
            if now == last && (moved || start.elapsed() >= SETTLE_QUIET) {
                return true;
            }
            last = now;
        }
        // Hic ornek alinamadiysa oynadigi soylenemez.
        last.is_none()
    }
}

pub(crate) fn stale(e: Error) -> Error {
    match e {
        Error::Stopped | Error::Paused | Error::Stale(_) => e,
        other => Error::Stale(format!("pencere dogrulanamadi ({other})")),
    }
}
