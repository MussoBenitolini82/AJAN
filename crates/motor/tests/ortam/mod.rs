//! Bellekte sahte masaustu: hicbir gercek girdi ya da yakalama yok.
#![allow(dead_code)]
use motor::*;
use ortak::*;
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub type Hook = Box<dyn FnMut(&mut World) + Send>;

pub struct World {
    pub windows: Vec<WindowInfo>,
    pub front: Option<isize>,
    pub elements: Vec<Element>,
    pub focused: Option<Element>,
    pub doc_url: Option<(isize, String)>,
    pub hash: u64,
    pub size: (u32, u32),
    pub monitors: Vec<Rect>,
    /// Gonderilen her sey.
    pub sent: Vec<String>,
    pub captured: Vec<Target>,
    pub listed: Vec<isize>,
    pub released: usize,
    pub active: Vec<bool>,
    pub asked: Vec<ConfirmRequest>,
    pub approve: bool,
    /// Iptal/durdurma gelene dek onay penceresi acik kalsin.
    pub confirm_blocks: bool,
    pub on_confirm: Option<Hook>,
    pub on_send: Option<Hook>,
    pub on_active: Option<Hook>,
    pub act_error: Option<Error>,
    pub panic_on_send: bool,
    /// Her yakalamada ozet degissin (animasyon).
    pub animate: bool,
    /// Her yakalamada cagrilir: zamana bagli ekran degisimi.
    pub on_capture: Option<Hook>,
    pub capture_error: Option<Error>,
    /// Donmus pencere: yakalama bu kadar surer.
    pub capture_delay: Duration,
    /// windows() listesinde olmayan ust pencere (menu, gorev cubugu) ve ogesi.
    pub over: Option<(WindowInfo, Element)>,
    /// Bu pencere hedefe ait sayilir.
    pub owned: Option<isize>,
    pub no_hit: bool,
    /// Liste bu kadar surer; sure yetmezse zaman asimi.
    pub list_needs: Duration,
    pub budgets: Vec<Duration>,
    /// Bu kadar `refind` once "yok" der (arayuz o an tazeleniyor).
    pub refind_misses: usize,
    /// Kirpilan uzun deger sorulunca verilir mi?
    pub tam_okunur: bool,
    /// Gosterilen adimlar ve o ana dek gonderilen girdi sayisi; kaldirma "-".
    pub cues: Vec<(String, usize)>,
    /// Gostergenin hedefe varma suresi.
    pub glide: Duration,
}

#[derive(Clone)]
pub struct Fake(pub Arc<Mutex<World>>);

pub fn window(hwnd: isize, exe: &str, title: &str) -> WindowInfo {
    WindowInfo {
        hwnd,
        pid: 4_000_000_000 + hwnd as u32,
        start_time: 7,
        exe: exe.into(),
        title: title.into(),
        rect: Rect { x: 0, y: 0, w: 1000, h: 800 },
        foreground: false,
        elevated: false,
    }
}

pub fn element(no: u32, role: &str, name: &str, y: i32, acts: &[ElementAct]) -> Element {
    Element {
        no,
        role: role.into(),
        name: name.into(),
        value: None,
        rect: Rect { x: 10, y, w: 100, h: 20 },
        enabled: true,
        focused: false,
        password: false,
        hwnd: 1,
        runtime_id: vec![no as i32],
        acts: acts.to_vec(),
    }
}

impl World {
    pub fn new() -> Self {
        World {
            windows: vec![window(1, "notepad.exe", "Not"), window(2, "gizli.exe", "Banka")],
            front: Some(1),
            elements: vec![
                element(1, "button", "Kaydet", 10, &[ElementAct::Invoke]),
                element(2, "button", "Tuval", 50, &[]),
                element(3, "field", "Ad", 90, &[ElementAct::SetValue, ElementAct::Focus]),
                element(4, "field", "Eski", 130, &[ElementAct::Focus]),
            ],
            focused: Some(element(3, "field", "Ad", 90, &[])),
            doc_url: None,
            hash: 100,
            size: (1000, 800),
            monitors: vec![],
            sent: vec![],
            captured: vec![],
            listed: vec![],
            released: 0,
            active: vec![],
            asked: vec![],
            approve: true,
            confirm_blocks: false,
            on_confirm: None,
            on_send: None,
            on_active: None,
            act_error: None,
            panic_on_send: false,
            animate: false,
            on_capture: None,
            capture_error: None,
            capture_delay: Duration::ZERO,
            over: None,
            owned: None,
            no_hit: false,
            list_needs: Duration::ZERO,
            budgets: vec![],
            refind_misses: 0,
            tam_okunur: true,
            cues: vec![],
            glide: Duration::ZERO,
        }
    }
    pub fn win(&mut self, h: isize) -> &mut WindowInfo {
        self.windows.iter_mut().find(|w| w.hwnd == h).unwrap()
    }
}

impl Fake {
    pub fn with<T>(&self, f: impl FnOnce(&mut World) -> T) -> T {
        f(&mut self.0.lock().unwrap_or_else(|e| e.into_inner()))
    }
    /// Gercek gibi: uzun deger 200 karakterde kesilir.
    fn kirpik(e: &Element) -> Element {
        let mut e = e.clone();
        if let Some((i, _)) = e.value.as_ref().and_then(|v| v.char_indices().nth(200)) {
            e.value = e.value.map(|v| format!("{}…", &v[..i]));
        }
        e
    }
    fn send(&self, s: String) -> Result<()> {
        let panics = self.with(|w| {
            w.sent.push(s);
            w.hash += 1;
            if let Some(mut h) = w.on_send.take() {
                h(w);
                w.on_send = Some(h);
            }
            w.panic_on_send
        });
        if panics {
            panic!("sahte panik");
        }
        Ok(())
    }
    pub fn sent(&self) -> Vec<String> {
        self.with(|w| w.sent.clone())
    }
}

impl Screen for Fake {
    fn capture(&self, t: &Target, max_edge: u32) -> Result<Frame> {
        std::thread::sleep(self.with(|w| w.capture_delay));
        self.with(|w| {
            w.captured.push(t.clone());
            if let Some(mut h) = w.on_capture.take() {
                h(w);
                w.on_capture = Some(h);
            }
            if let Some(e) = &w.capture_error {
                return Err(e.clone());
            }
            if w.animate {
                w.hash += 1;
            }
            let region = match t {
                Target::Window(x) => x.rect,
                Target::Monitor(_) => Rect { x: 0, y: 0, w: 1920, h: 1080 },
            };
            let (a, b) = w.size;
            let k = (max_edge as f64 / a.max(b) as f64).min(1.0);
            let (width, height) = ((a as f64 * k) as u32, (b as f64 * k) as u32);
            Ok(Frame { jpeg: b"jpeg".to_vec(), width, height, region, hash: w.hash })
        })
    }
    fn monitors(&self) -> Result<Vec<Rect>> {
        Ok(self.with(|w| w.monitors.clone()))
    }
}
impl Input for Fake {
    fn click(&self, stop: &StopToken, x: i32, y: i32, b: Button, n: u8) -> Result<()> {
        stop.check()?;
        self.send(format!("tik {x},{y} {b:?} {n}"))
    }
    fn type_text(&self, stop: &StopToken, t: &str) -> Result<()> {
        stop.check()?;
        self.send(format!("yaz {t}"))
    }
    fn type_secret(&self, stop: &StopToken, t: &str) -> Result<()> {
        stop.check()?;
        self.send(format!("gizli {t}"))
    }
    fn key(&self, stop: &StopToken, c: &str) -> Result<()> {
        stop.check()?;
        self.send(format!("tus {c}"))
    }
    fn scroll(&self, stop: &StopToken, dx: i32, dy: i32, at: Option<(i32, i32)>) -> Result<()> {
        stop.check()?;
        self.send(format!("kaydir {dx},{dy} {at:?}"))
    }
    fn drag(&self, stop: &StopToken, a: (i32, i32), b: (i32, i32)) -> Result<()> {
        stop.check()?;
        self.send(format!("surukle {a:?} {b:?}"))
    }
    fn release_all(&self) {
        self.with(|w| w.released += 1);
    }
}
impl Elements for Fake {
    fn list(&self, win: &WindowInfo, _: usize, budget: Duration) -> Result<Vec<Element>> {
        let needs = self.with(|w| {
            w.budgets.push(budget);
            w.list_needs
        });
        std::thread::sleep(needs.min(budget));
        if needs > budget {
            return Err(Error::Timeout);
        }
        self.with(|w| {
            w.listed.push(win.hwnd);
            Ok(w.elements.iter().filter(|e| e.hwnd == win.hwnd).map(Self::kirpik).collect())
        })
    }
    fn refind(&self, e: &Element) -> Result<Element> {
        if self.with(|w| {
            let n = w.refind_misses;
            w.refind_misses = n.saturating_sub(1);
            n > 0
        }) {
            return Err(Error::Stale("oge artik ekranda yok".into()));
        }
        self.with(|w| w.elements.iter().find(|x| x.runtime_id == e.runtime_id).map(Self::kirpik))
            .ok_or_else(|| Error::Stale("oge yok".into()))
    }
    fn full_value(&self, e: &Element) -> Result<Option<String>> {
        Ok(self.with(|w| w.elements.iter().find(|x| w.tam_okunur && x.runtime_id == e.runtime_id).and_then(|x| x.value.clone())))
    }
    fn at_point(&self, x: i32, y: i32) -> Result<Option<Element>> {
        // Gercek gibi: en ust pencere, icindeki oge, yoksa pencerenin kendisi.
        Ok(self.with(|w| {
            if w.no_hit {
                return None;
            }
            if let Some((_, e)) = w.over.as_ref().filter(|(o, _)| o.rect.contains(x, y)) {
                return Some(e.clone());
            }
            let top = w.windows.iter().find(|t| t.rect.contains(x, y))?;
            let el = w.elements.iter().find(|e| e.hwnd == top.hwnd && e.rect.contains(x, y)).cloned();
            Some(el.unwrap_or_else(|| {
                let mut e = element(0, "window", "", 0, &[]);
                (e.rect, e.hwnd) = (top.rect, top.hwnd);
                e
            }))
        }))
    }
    fn focused(&self) -> Result<Option<Element>> {
        Ok(self.with(|w| w.focused.as_ref().map(Self::kirpik)))
    }
    fn focused_document_url(&self) -> Result<Option<(isize, String)>> {
        Ok(self.with(|w| w.doc_url.clone()))
    }
    fn act(&self, stop: &StopToken, e: &Element, a: ElementAct, t: Option<&str>) -> Result<()> {
        stop.check()?;
        if let Some(err) = self.with(|w| w.act_error.clone()) {
            self.with(|w| w.sent.push(format!("denendi {a:?}")));
            return Err(err);
        }
        if a == ElementAct::Focus {
            self.with(|w| w.focused = Some(e.clone()));
        }
        self.send(format!("oge {} {a:?} {}", e.name, t.unwrap_or("-")))
    }
}
impl Desktop for Fake {
    fn windows(&self) -> Result<Vec<WindowInfo>> {
        Ok(self.with(|w| w.windows.clone()))
    }
    fn foreground(&self) -> Result<Option<WindowInfo>> {
        Ok(self.with(|w| w.windows.iter().find(|x| Some(x.hwnd) == w.front).cloned()))
    }
    fn refresh(&self, old: &WindowInfo) -> Result<WindowInfo> {
        self.with(|w| w.windows.iter().chain(w.over.iter().map(|o| &o.0)).find(|x| x.hwnd == old.hwnd).cloned())
            .ok_or_else(|| Error::NotFound("pencere".into()))
    }
    fn focus(&self, x: &WindowInfo) -> Result<()> {
        self.with(|w| w.front = Some(x.hwnd));
        self.send(format!("one {}", x.hwnd))
    }
    fn open_app(&self, n: &str) -> Result<()> {
        self.send(format!("ac {n}"))
    }
    fn open_url(&self, u: &str) -> Result<()> {
        self.send(format!("adres {u}"))
    }
}
impl Confirm for Fake {
    fn ask(&self, r: &ConfirmRequest, stop: &StopToken, _: Duration) -> bool {
        let blocks = self.with(|w| {
            w.asked.push(r.clone());
            if let Some(mut h) = w.on_confirm.take() {
                h(w);
            }
            w.confirm_blocks
        });
        for _ in 0..500 {
            if !blocks {
                break;
            }
            if stop.check().is_err() {
                return false;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        self.with(|w| w.approve)
    }
}

/// "Onayli" ve alt+f4 onay ister, "Sil" ve parola engellenir, bilinmeyen nokta onay ister.
pub fn risk(a: &Action, c: &RiskContext) -> Risk {
    let name = c.element.map_or("", |e| e.name.as_str());
    let pass = c.element.is_some_and(|e| e.password) || c.focused.is_some_and(|e| e.password);
    match a {
        _ if pass && !matches!(a, Action::Key { combo } if matches!(combo.as_str(), "enter" | "tab")) => {
            Risk::Block("parola".into())
        }
        _ if name == "Sil" => Risk::Block("silme".into()),
        _ if c.window.is_some_and(|w| w.title == "Tehlikeli") => Risk::Block("pencere".into()),
        Action::Key { combo } if combo == "enter" && c.focused.is_some_and(|f| f.name == "Sohbet") => {
            Risk::Confirm("gonderir".into())
        }
        Action::Type { .. } if c.focused.is_none_or(|f| f.role == "document") => Risk::Confirm("terminal".into()),
        _ if name == "Onayli" => Risk::Confirm("kaydetme".into()),
        Action::Key { combo } if combo == "alt+f4" => Risk::Confirm("kapatma".into()),
        Action::ClickPoint { .. } if c.element.is_none_or(|e| e.name.is_empty()) => Risk::Confirm("bilinmeyen yer".into()),
        _ => Risk::Allow,
    }
}

pub struct Kit {
    pub fake: Fake,
    pub stop: StopToken,
    pub engine: Arc<Engine>,
}

pub fn config(mode: Mode) -> Config {
    Config { mode, only_app: None, max_edge: 2000, confirm_timeout: Duration::from_secs(5), log_path: None }
}

pub fn kit_cfg(cfg: Config) -> Kit {
    kur(cfg, Arc::new(risk), None)
}
/// Sahte masaustu, gercek guvenlik kapisi.
pub fn guvenli_kit() -> Kit {
    kur(config(Mode::Drive), Arc::new(|a: &Action, c: &RiskContext| guvenlik::assess(a, c)), Some(Arc::new(guvenlik::siradan)))
}
fn kur(cfg: Config, risk: RiskFn, siradan: Option<SiradanFn>) -> Kit {
    let fake = Fake(Arc::new(Mutex::new(World::new())));
    let stop = StopToken::new();
    let f = Arc::new(fake.clone());
    let a = fake.clone();
    let parts = Parts {
        screen: f.clone(),
        input: f.clone(),
        elements: f.clone(),
        desktop: f.clone(),
        confirm: f,
        risk,
        stop: stop.clone(),
        active: Arc::new(move |on| {
            a.with(|w| {
                w.active.push(on);
                if let Some(mut h) = w.on_active.take() {
                    h(w);
                    w.on_active = Some(h);
                }
            })
        }),
    };
    let o = fake.clone();
    let popups = Arc::new(move |p: isize, w: isize| w == 1 && o.with(|x| x.owned == Some(p)));
    let c = fake.clone();
    let pointer: PointerFn = Arc::new(move |cue| {
        c.with(|w| {
            let n = w.sent.len();
            let text = cue.map_or("-".into(), |c| {
                let r = c.rect.map_or(String::new(), |r| format!(" {},{},{},{}", r.x, r.y, r.w, r.h));
                format!("{}|{}{r}{}", c.verb, c.name.unwrap_or(""), if c.hold { "" } else { " soner" })
            });
            w.cues.push((text, n));
            w.glide
        })
    });
    let mut engine = Engine::new(parts, cfg).with_popups(popups).with_pointer(pointer);
    if let Some(f) = siradan {
        engine = engine.with_siradan(f);
    }
    Kit { fake, stop, engine: Arc::new(engine) }
}
pub fn kit(mode: Mode) -> Kit {
    kit_cfg(config(mode))
}
impl Kit {
    pub fn look(&self) -> Observation {
        self.engine.observe(&ObserveOptions::default()).unwrap()
    }
    /// Bak ve yap.
    pub fn go(&self, a: Vec<Action>) -> ActOutcome {
        let id = self.look().id;
        self.engine.act(Some(id), a)
    }
}
pub fn click(no: u32) -> Action {
    Action::ClickElement { no, button: Button::Left, count: 1 }
}
pub fn point(x: i32, y: i32) -> Action {
    Action::ClickPoint { x, y, button: Button::Left, count: 1 }
}
pub fn err(o: &ActOutcome, i: usize) -> &Error {
    match &o.steps[i].status {
        StepStatus::Failed(e) => e,
        s => panic!("hata beklendi: {s:?}"),
    }
}
