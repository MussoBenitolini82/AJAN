//! Eylem dongusu: her adimda durdurma -> pencere -> oge -> risk -> onay -> yeniden dogrulama -> girdi.
use crate::metin::escape;
use crate::*;
use std::sync::mpsc::{channel, Receiver, Sender};

const CHUNK: usize = 500;
const TICK: Duration = Duration::from_millis(10);
/// Onaydan sonra yanip sonen imlec ve baslik gecisi eski goruntuye bu surede doner.
const BLINK_WAIT: Duration = Duration::from_millis(1300);
/// Tab/Enter odagi gecikmeli tasiyabilir.
const FOCUS_LAG: Duration = Duration::from_millis(20);
/// Onay penceresi kapaninca hedefin yeniden one gelmesi icin.
const FRONT_WAIT: Duration = Duration::from_millis(600);
/// Bu kadar ve daha kisa bekleme aynen uyunur; daha uzunu da bundan once bitmez.
const WAIT_MIN: Duration = Duration::from_millis(1500);
/// Beklerken ekrana bakma araligi.
const WAIT_STEP: Duration = Duration::from_millis(150);
/// Degisen ekran bu kadar sabit kalinca durulmus sayilir (imlec ~530 ms'de bir yanip soner).
const WAIT_CALM: Duration = Duration::from_millis(700);
/// Yakalama yavassa iki ornek yetmez: aradaki degisim kacmis olabilir.
const WAIT_SAMPLES: u32 = 3;

/// Panikte bile tuslari birakir ve `active(false)` der.
struct Acting<'a> {
    parts: &'a Parts,
    state: &'a Mutex<State>,
    release: bool,
    failed: bool,
}
impl<'a> Acting<'a> {
    fn new(e: &'a Engine) -> Self {
        let release = e.mode() == Mode::Drive;
        let g = Acting { parts: &e.parts, state: &e.state, release, failed: false };
        (g.parts.active)(true);
        g
    }
}
impl Drop for Acting<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            // Ne gonderildigi bilinmiyor: eski numaralar kullanilamaz.
            lock(self.state).latest = None;
        }
        if self.release && (self.failed || std::thread::panicking()) {
            self.parts.input.release_all();
        }
        (self.parts.active)(false);
    }
}

/// Pencere ve ekran ozeti.
type Look = (isize, u64);

/// Bekleme sirasinda ekran degisip duruldu mu?
struct Calm {
    /// Ilk ornek bekleme basindaki ekrandir.
    seen: Vec<Look>,
    last: Option<Look>,
    /// Son ekran bu beklemede ilk kez goruldu. Eskiye donus (yanip sonme) ilerleme sayilmaz.
    fresh: bool,
    since: Instant,
    count: u32,
}
impl Calm {
    fn new() -> Self {
        Calm { seen: vec![], last: None, fresh: false, since: Instant::now(), count: 0 }
    }
    /// Yeni ornek; `None` yakalanamadi demektir ve sabit kalma suresini sifirlar.
    fn add(&mut self, look: Option<Look>) -> bool {
        let Some(k) = look else {
            self.count = 0;
            return false;
        };
        if self.last != Some(k) {
            self.fresh = !self.seen.is_empty() && !self.seen.contains(&k);
            self.seen.push(k);
            self.last = Some(k);
            self.count = 0;
        }
        if self.count == 0 {
            self.since = Instant::now();
        }
        self.count += 1;
        self.fresh && self.count >= WAIT_SAMPLES && self.since.elapsed() >= WAIT_CALM
    }
}

struct Run<'a> {
    snap: Option<Arc<Snapshot>>,
    base: u64,
    cancel: &'a Cancel,
    /// Masaustune bir sey gonderildi (ya da gonderilmis olabilir).
    sent: bool,
    note: Option<String>,
}

/// Bir adimin, girdiden hemen once dogrulanmis hedefi.
#[derive(Default)]
struct Ready {
    window: Option<WindowInfo>,
    live: Option<Element>,
    /// Noktalarin altinda su an gercekten duran ogeler.
    hits: Vec<Hit>,
    /// Modelin suruklenen noktalarda gordugu ogeler.
    seen: Vec<Element>,
    focused: Option<Element>,
    semantic: Option<ElementAct>,
    points: Vec<(i32, i32)>,
}

struct Hit {
    el: Element,
    /// Hedef pencerenin acilir menusu gibi, ona ait baska bir pencere.
    popup: Option<WindowInfo>,
}

type Key<'a> = (&'a [i32], &'a str, &'a str, bool);
fn key(e: &Element) -> Key<'_> {
    (&e.runtime_id, &e.role, &e.name, e.password)
}

/// Icinde her sey olabilen oge: kimligi, gosterdigi seyin ayni kaldigini kanitlamaz.
fn container(e: &Element) -> bool {
    matches!(e.role.as_str(), "window" | "group" | "document" | "image")
}

fn editable(e: &Element) -> bool {
    matches!(e.role.as_str(), "field" | "combobox" | "document")
}

impl Ready {
    /// Hedefi yalniz pikseller ayirt edebilir mi?
    fn blind(&self, a: &Action) -> bool {
        self.hits.iter().any(|h| container(&h.el))
            || (matches!(a, Action::Type { .. } | Action::Key { .. })
                && self.focused.as_ref().is_none_or(container))
    }
    /// Onaylanan sey hala ayni sey mi?
    fn same(&self, o: &Ready) -> bool {
        fn win(w: &WindowInfo) -> (isize, u32, u64, &str) {
            (w.hwnd, w.pid, w.start_time, &w.title)
        }
        fn hit(h: &Hit) -> (Key<'_>, Option<(isize, u32, u64, &str)>) {
            (key(&h.el), h.popup.as_ref().map(win))
        }
        self.window.as_ref().map(win) == o.window.as_ref().map(win)
            && self.live.as_ref().map(key) == o.live.as_ref().map(key)
            && self.focused.as_ref().map(key) == o.focused.as_ref().map(key)
            && self.hits.iter().map(hit).eq(o.hits.iter().map(hit))
            && self.seen.iter().map(key).eq(o.seen.iter().map(key))
            && self.semantic == o.semantic
    }
}

fn needs_snapshot(a: &Action) -> bool {
    !matches!(
        a,
        Action::FocusWindow { .. } | Action::OpenApp { .. } | Action::OpenUrl { .. } | Action::Wait { .. }
    )
}

/// Boyut ve bicim sinirlari; parti baslamadan denetlenir.
fn validate(a: &Action) -> Result<()> {
    let bad = |s: &str| Err(Error::Unsupported(s.into()));
    let plain =
        |s: &str, max: usize| !s.trim().is_empty() && s.chars().count() <= max && !s.chars().any(char::is_control);
    match a {
        Action::ClickElement { count, .. } | Action::ClickPoint { count, .. } if !(1..=3).contains(count) => {
            bad("adet 1-3 olmali")
        }
        Action::SetText { text, .. } | Action::Type { text } if text.chars().count() > MAX_TEXT => {
            bad("metin cok uzun")
        }
        Action::SetText { text, .. } | Action::Type { text }
            if text.chars().any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t')) =>
        {
            bad("metinde denetim karakteri olamaz")
        }
        Action::Type { text } if text.is_empty() => bad("metin bos"),
        Action::Key { combo } if !plain(combo, 64) => bad("tus gecersiz"),
        Action::Scroll { dx, dy, .. }
            if (*dx == 0 && *dy == 0)
                || !(-MAX_SCROLL..=MAX_SCROLL).contains(dx)
                || !(-MAX_SCROLL..=MAX_SCROLL).contains(dy) =>
        {
            bad("kaydirma miktari gecersiz")
        }
        Action::OpenApp { name } if !plain(name, 260) => bad("uygulama adi gecersiz"),
        Action::OpenUrl { url } => {
            let low = url.to_ascii_lowercase();
            let web = low.starts_with("https://") || low.starts_with("http://");
            if !web || !plain(url, MAX_URL) || url.contains(char::is_whitespace) {
                return bad("yalniz http/https adresi acilir");
            }
            Ok(())
        }
        Action::Wait { ms } if *ms > MAX_WAIT_MS => bad("bekleme en cok 10000 ms"),
        _ => Ok(()),
    }
}

/// Secili uygulamadan cikaran sistem kisayollari.
fn leaves_app(combo: &str) -> bool {
    let low = combo.to_lowercase();
    let k: Vec<&str> = low.split('+').map(str::trim).collect();
    let has = |names: &[&str]| k.iter().any(|p| names.contains(p));
    has(&["win", "lwin", "rwin", "windows", "super", "meta", "cmd"])
        || (has(&["alt", "lalt", "ralt", "menu"]) && has(&["tab", "esc", "escape"]))
        || (has(&["ctrl", "control", "lctrl", "rctrl"]) && has(&["esc", "escape"]))
}

fn role_tr(role: &str) -> &'static str {
    match role {
        "button" => "düğmesi",
        "field" => "alanı",
        "link" => "bağlantısı",
        "tab" => "sekmesi",
        "menuitem" => "menü öğesi",
        "checkbox" => "onay kutusu",
        "radio" => "seçeneği",
        "combobox" => "açılır listesi",
        "document" => "belgesi",
        _ => "öğesi",
    }
}

fn name_el(e: &Element) -> String {
    format!("\"{}\" {}", escape(&e.name, 2000), role_tr(&e.role))
}

fn name_or(e: Option<&Element>, none: &str) -> String {
    e.map_or_else(|| none.to_string(), name_el)
}

/// Kullaniciya gosterilen, ne olacagini aynen soyleyen cumle.
fn describe(a: &Action, p: &Ready) -> String {
    let place = p.window.as_ref().map_or(String::new(), |w| {
        format!("{} uygulamasının \"{}\" penceresinde ", escape(&w.exe, 260), escape(&w.title, 600))
    });
    let click = |b: Button, n: u8| {
        let b = match b {
            Button::Left => "sol",
            Button::Right => "sağ",
            Button::Middle => "orta",
        };
        match n {
            1 => format!("{b} düğmeyle tıklanacak"),
            n => format!("{b} düğmeyle {n} kez tıklanacak"),
        }
    };
    let hit = |i: usize| p.hits.get(i).map(|h| &h.el);
    let unknown = "ne olduğu bilinmeyen bir yer";
    let body = match a {
        Action::ClickElement { button, count, .. } => {
            let mut s = format!("{} üzerine {}", name_or(p.live.as_ref(), unknown), click(*button, *count));
            if let Some(h) = hit(0).filter(|h| p.live.as_ref().is_some_and(|l| l.name != h.name)) {
                s.push_str(&format!(" (noktada görünen: {})", name_el(h)));
            }
            s
        }
        Action::ClickPoint { x, y, button, count } => {
            let what = name_or(hit(0).or(p.live.as_ref()), unknown);
            format!("({x}, {y}) noktasına {}; orada: {what}", click(*button, *count))
        }
        Action::SetText { text, .. } => format!(
            "{} içeriği silinip yerine şu yazılacak: {}",
            name_or(p.live.as_ref(), unknown),
            shown(text)
        ),
        Action::Type { text } => format!(
            "odaktaki {} içine şu yazılacak: {}",
            name_or(p.focused.as_ref(), "bilinmeyen öğe"),
            shown(text)
        ),
        Action::Key { combo } => format!(
            "\"{}\" tuşuna basılacak (odaktaki: {})",
            escape(combo, 64),
            name_or(p.focused.as_ref(), "bilinmeyen öğe")
        ),
        Action::Scroll { dx, dy, .. } => format!("kaydırılacak (yatay {dx}, dikey {dy})"),
        Action::Drag { from, to } => format!(
            "{from:?} noktasındaki {}, {to:?} noktasına sürüklenip bırakılacak; orada: {}",
            name_or(hit(0), unknown),
            name_or(hit(1), unknown)
        ),
        Action::OpenApp { name } => format!("\"{}\" uygulaması açılacak", escape(name, 260)),
        Action::OpenUrl { url } => format!("tarayıcıda şu adres açılacak: {}", escape(url, MAX_URL)),
        Action::FocusWindow { .. } => "çalışılacak; pencere öne getirilecek".into(),
        Action::Wait { ms } => format!("{ms} ms beklenecek"),
    };
    let popup = p.hits.iter().find_map(|h| h.popup.as_ref()).map_or(String::new(), |w| {
        format!(" (üstte açılan kendi penceresi: \"{}\")", escape(&w.title, 600))
    });
    format!("{place}{body}{popup}")
}

/// Metnin tamami: onaylanan hicbir sey gizlenmez. Denetim karakterleri kacirilir, satir uydurulamaz.
fn shown(text: &str) -> String {
    format!("\"{}\"", escape(text, usize::MAX))
}

impl Engine {
    pub fn act(&self, observation_id: Option<u64>, actions: Vec<Action>) -> ActOutcome {
        self.act_with(observation_id, actions, &ActOptions::default())
    }

    pub fn act_with(&self, id: Option<u64>, actions: Vec<Action>, opts: &ActOptions) -> ActOutcome {
        let _run = lock(&self.run);
        let _busy = Busy::new(&self.busy);
        let start = Instant::now();
        let mut run = Run {
            snap: self.snapshot(id).ok(),
            base: self.parts.stop.epoch(),
            cancel: &opts.cancel,
            sent: false,
            note: None,
        };
        let mut steps: Vec<StepResult> = actions
            .iter()
            .enumerate()
            .map(|(index, a)| StepResult {
                index,
                kind: kind(a),
                status: StepStatus::Skipped,
                message: "atlandı".into(),
                ms: 0,
            })
            .collect();

        // Parti basta gecersizse hicbir adim calismaz.
        let early = if actions.len() > MAX_ACTIONS {
            Some((0, Error::Unsupported(format!("bir cagrida en cok {MAX_ACTIONS} adim"))))
        } else {
            actions.iter().enumerate().find_map(|(i, a)| {
                let known = || if needs_snapshot(a) { self.snapshot(id).map(|_| ()) } else { Ok(()) };
                validate(a).and_then(|_| known()).err().map(|e| (i, e))
            })
        };
        let mut waited = false;
        if let Some((i, e)) = early {
            fail(&mut steps[i], e, None);
            self.log.step(&steps[i]);
        } else {
            let mut acting = self.sends().then(|| Acting::new(self));
            for (a, out) in actions.iter().zip(steps.iter_mut()) {
                let t = Instant::now();
                run.note = None;
                let r = self.step(&mut run, a);
                out.ms = t.elapsed().as_millis() as u64;
                let failed = r.is_err();
                match r {
                    Ok((status, message)) => {
                        waited |= matches!(a, Action::Wait { .. });
                        (out.status, out.message) = (status, message);
                    }
                    Err(e) => fail(out, e, run.note.take()),
                }
                self.log.step(out);
                if failed {
                    if let Some(g) = &mut acting {
                        g.failed = true;
                    }
                    break;
                }
            }
        }

        let was_stale = steps.iter().any(|s| matches!(s.status, StepStatus::Failed(Error::Stale(_))));
        let mut settle_ms = 0;
        let mut observation = None;
        // Durdurma, duraklatma ya da iptalden sonra ne durulma beklenir ne ekrana bakilir.
        if (run.sent || waited || was_stale) && self.guard(&run).is_ok() {
            let snap = run.snap.as_deref();
            let hwnd = snap.and_then(|s| s.window.as_ref()).map(|w| w.hwnd);
            let pick = || self.next_pick(snap);
            if run.sent {
                let t = Instant::now();
                self.settle(&pick(), hwnd.zip(snap.and_then(|s| s.hash)), &|| self.guard(&run).is_ok());
                settle_ms = t.elapsed().as_millis() as u64;
            }
            let edge = snap.map_or(self.cfg.max_edge, |s| s.max_edge);
            if self.guard(&run).is_ok() {
                observation = self.look(pick(), id, opts.image, edge).ok();
            }
        }
        if run.sent && observation.is_none() {
            // Ekran degisti ama yeni bakis yok: eski numaralar artik kullanilamaz.
            lock(&self.state).latest = None;
        }
        let total_ms = start.elapsed().as_millis() as u64;
        self.log.batch(steps.len(), settle_ms, total_ms);
        ActOutcome { steps, observation, settle_ms, total_ms }
    }

    /// Surus: one gelen iletisim kutusu gorulsun. Digerlerinde ayni pencerede kal.
    fn next_pick(&self, snap: Option<&Snapshot>) -> Pick {
        match snap.and_then(|s| s.window.as_ref()) {
            Some(w) if self.mode() != Mode::Drive => Pick::Prefer(w.hwnd),
            _ => Pick::Front,
        }
    }

    fn sends(&self) -> bool {
        matches!(self.mode(), Mode::Drive | Mode::Background)
    }

    fn guard(&self, run: &Run) -> Result<()> {
        if run.cancel.is_cancelled() {
            return Err(Error::Blocked(CANCELLED.into()));
        }
        if !self.sends() {
            return self.not_stopped();
        }
        self.parts.stop.check()?;
        if self.parts.stop.epoch() != run.base {
            // Iki okuma arasinda durdurulduysa "duraklatildi" deme.
            self.parts.stop.check()?;
            return Err(Error::Paused);
        }
        Ok(())
    }

    fn step(&self, run: &mut Run, a: &Action) -> Result<(StepStatus, String)> {
        self.guard(run)?;
        if let Action::Wait { ms } = a {
            let early = self.wait(run, Duration::from_millis(*ms as u64))?;
            let text = early.map_or("tamam".into(), |d| format!("ekran duruldu, {} ms'de bitti", d.as_millis()));
            return Ok((StepStatus::Done, text));
        }
        let mut pointer = false;
        loop {
            let mut p = self.prepare(run, a, pointer)?;
            let risk = self.risk_of(a, &p);
            if let Risk::Block(why) = risk {
                return Err(Error::Blocked(why));
            }
            if !self.sends() {
                if self.mode() == Mode::Guide {
                    self.point(a, &p);
                }
                let ask = if matches!(risk, Risk::Confirm(_)) { " (onay gerekir)" } else { "" };
                return Ok((StepStatus::Planned, format!("yapılmadı, plan: {}{ask}", describe(a, &p))));
            }
            if let Risk::Confirm(why) = risk {
                p = self.confirmed(run, a, p, &why, pointer)?;
            }
            self.guard(run)?;
            self.point(a, &p);
            match self.send(run, a, &p) {
                // Yalniz "hic yapilmadi" demek olan Unsupported fareye doner; her sey yeniden denetlenir.
                Err(Error::Unsupported(_))
                    if matches!(a, Action::ClickElement { .. })
                        && p.semantic.is_some()
                        && self.mode() == Mode::Drive =>
                {
                    pointer = true;
                    self.guard(run)?;
                }
                r => return r.map(|_| (StepStatus::Done, "tamam".into())),
            }
        }
    }

    /// En cok `max` bekler. Ekran beklerken degisip durulursa gecen sureyi dondurur, yoksa `None`.
    fn wait(&self, run: &Run, max: Duration) -> Result<Option<Duration>> {
        let start = Instant::now();
        let watch = (max > WAIT_MIN).then(|| self.watcher());
        let pick = self.next_pick(run.snap.as_deref());
        let mut calm = Calm::new();
        // Yakalamasi suren pencere ve sonraki bakis ani.
        let mut asked: Option<isize> = None;
        let mut next = start;
        while let Some(left) = max.checked_sub(start.elapsed()).filter(|d| !d.is_zero()) {
            if let Some((ask, got)) = &watch {
                if let Some(hwnd) = asked {
                    if let Ok(hash) = got.try_recv() {
                        asked = None;
                        if calm.add(hash.map(|h| (hwnd, h))) && start.elapsed() >= WAIT_MIN {
                            return Ok(Some(start.elapsed()));
                        }
                    }
                } else if Instant::now() >= next {
                    next = Instant::now() + WAIT_STEP;
                    match self.pick(&pick) {
                        Ok(t) => {
                            let hwnd = if let Target::Window(w) = &t { w.hwnd } else { 0 };
                            asked = ask.send(t).is_ok().then_some(hwnd);
                        }
                        Err(_) => {
                            calm.add(None);
                        }
                    }
                }
            }
            std::thread::sleep(left.min(TICK * 2));
            self.guard(run)?;
        }
        Ok(None)
    }

    /// Ozeti ayri parcacikta alir: donmus pencerenin yakalanmasi durdurmayi ve sureyi geciktirmez.
    /// Parcacik acilmaz ya da cokerse kanal kapanir, bekleme sureye doner.
    fn watcher(&self) -> (Sender<Target>, Receiver<Option<u64>>) {
        let (ask, targets) = channel::<Target>();
        let (give, got) = channel();
        let screen = self.parts.screen.clone();
        let _ = std::thread::Builder::new().name("bekle-ekran".into()).spawn(move || {
            for t in targets {
                let hash = screen.capture_hash(&t).ok().flatten().map(|(_, h)| h);
                if give.send(hash).is_err() {
                    return;
                }
            }
        });
        (ask, got)
    }

    fn point(&self, a: &Action, p: &Ready) {
        let Some(f) = &self.pointer else { return };
        let at = match (&p.live, p.points.first()) {
            (Some(e), _) => e.rect,
            (None, Some(&(x, y))) => Rect { x, y, w: 1, h: 1 },
            _ => return,
        };
        f(at, &describe(a, p));
    }

    /// Tum aday ogeler, gercekten vurulan pencereler ve metnin icindeki tuslar icin en agir karar.
    fn risk_of(&self, a: &Action, p: &Ready) -> Risk {
        let w = p.window.as_ref();
        let mut all: Vec<(Option<&WindowInfo>, Option<&Element>)> =
            p.live.iter().chain(&p.seen).map(|e| (w, Some(e))).collect();
        for h in &p.hits {
            all.push((w, Some(&h.el)));
            if h.popup.is_some() {
                all.push((h.popup.as_ref(), Some(&h.el)));
            }
        }
        if all.is_empty() {
            all.push((w, None));
        }
        let mut worst = Risk::Allow;
        let mut weigh = |a: &Action, window, element, focused| {
            let ctx = RiskContext { mode: self.mode(), window, element, focused };
            match (self.parts.risk)(a, &ctx) {
                Risk::Confirm(_) if worst != Risk::Allow => {}
                Risk::Allow => {}
                r => worst = r,
            }
            matches!(worst, Risk::Block(_))
        };
        for (window, element) in all {
            if weigh(a, window, element, p.focused.as_ref()) {
                return worst;
            }
        }
        // Klavyeyle yazilan satir sonu Enter, sekme Tab, dugmedeki bosluk basmaktir.
        let typed = match a {
            Action::Type { text } => Some((text, p.focused.as_ref())),
            Action::SetText { text, .. } if p.semantic.is_none() => Some((text, p.live.as_ref())),
            _ => None,
        };
        if let Some((text, focused)) = typed {
            let on_button = focused.is_some_and(|f| !editable(f));
            let keys = [
                ("enter", text.contains(['\n', '\r'])),
                ("tab", text.contains('\t')),
                ("space", on_button && text.contains(' ')),
            ];
            for (combo, used) in keys {
                if used && weigh(&Action::Key { combo: combo.into() }, w, None, focused) {
                    break;
                }
            }
        }
        worst
    }

    fn confirmed(&self, run: &mut Run, a: &Action, p: Ready, why: &str, pointer: bool) -> Result<Ready> {
        // Taninmayan hedefte tek dayanak piksellerdir.
        let pixels = |p: &Ready| -> Result<Option<u64>> {
            match &p.window {
                Some(w) if p.blind(a) => {
                    let t = Target::Window(w.clone());
                    Ok(Some(self.parts.screen.capture(&t, MIN_EDGE)?.hash))
                }
                _ => Ok(None),
            }
        };
        let before = pixels(&p)?;
        let detail = format!("{}.\nNeden soruluyor: {}", describe(a, &p), escape(why, 1000));
        // Soru acikken girdi gondermiyoruz: nobet kapali, onaylayan fare duraklatma sayilmaz.
        // Cevaptan sonra her dokunus duraklatir; taban yenilenmedigi icin duraklama onayi yener.
        (self.parts.active)(false);
        self.guard(run)?;
        let req = ConfirmRequest { title: "Onay gerekiyor".into(), detail, needs_click: true };
        let answer = self.ask(req, run.cancel);
        (self.parts.active)(true);
        answer?;
        self.guard(run)?;
        if let (Some(w), Mode::Drive, true) = (&p.window, self.mode(), needs_snapshot(a)) {
            let end = Instant::now() + FRONT_WAIT;
            while !self.is_front(w)? && Instant::now() < end {
                std::thread::sleep(TICK);
                self.guard(run)?;
            }
        }

        if before.is_some() {
            let end = Instant::now() + BLINK_WAIT;
            while pixels(&p)? != before {
                self.guard(run)?;
                if Instant::now() > end {
                    return Err(Error::Stale("onay beklerken goruntu degisti; onay gecersiz".into()));
                }
                std::thread::sleep(TICK * 4);
            }
        }
        let now = self.prepare(run, a, pointer)?;
        if !p.same(&now) {
            return Err(Error::Stale("onay beklerken hedef degisti; onay gecersiz".into()));
        }
        match self.risk_of(a, &now) {
            Risk::Block(s) => Err(Error::Blocked(s)),
            Risk::Confirm(s) if s != why => Err(Error::Stale("onay nedeni degisti; onay gecersiz".into())),
            _ => Ok(now),
        }
    }

    /// Onay penceresine cocuk token verilir: Esc-Esc ve iptal kapatir, fare oynamasi kapatmaz.
    pub(crate) fn ask(&self, req: ConfirmRequest, cancel: &Cancel) -> Result<()> {
        struct Finish<'a>(&'a AtomicBool);
        impl Drop for Finish<'_> {
            fn drop(&mut self) {
                self.0.store(true, Ordering::SeqCst);
            }
        }
        let child = StopToken::new();
        let done = AtomicBool::new(false);
        let turn = self.mode_turn();
        let mode_moved = || self.mode_changing() || self.mode_turn() != turn;
        let parent = &self.parts.stop;
        let yes = std::thread::scope(|s| {
            s.spawn(|| {
                while !done.load(Ordering::SeqCst) {
                    if parent.state() == GuardState::Stopped || cancel.is_cancelled() || mode_moved() {
                        child.stop();
                        return;
                    }
                    std::thread::sleep(TICK);
                }
            });
            let _finish = Finish(&done);
            self.parts.confirm.ask(&req, &child, self.cfg.confirm_timeout)
        });
        self.not_stopped()?;
        if cancel.is_cancelled() {
            return Err(Error::Blocked(CANCELLED.into()));
        }
        if mode_moved() {
            return Err(Error::Paused);
        }
        if child.state() != GuardState::Ready {
            return Err(Error::Stopped);
        }
        match yes {
            true => Ok(()),
            false => Err(Error::Denied),
        }
    }

    fn is_front(&self, w: &WindowInfo) -> Result<bool> {
        Ok(self.parts.desktop.foreground()?.is_some_and(|f| f.hwnd == w.hwnd && same_owner(&f, w)))
    }

    /// Pencere hala ayni surec mi, izinli mi, yonetici degil mi, (suruste) onde mi.
    fn live_window(&self, old: &WindowInfo) -> Result<WindowInfo> {
        let w = self.parts.desktop.refresh(old).map_err(stale)?;
        if w.hwnd != old.hwnd || !same_owner(&w, old) {
            return Err(Error::Stale("pencere baska bir surece ait".into()));
        }
        if !self.allowed(&w) {
            return Err(Error::Blocked("bu pencere izinli degil".into()));
        }
        not_elevated(&w)?;
        if self.mode() == Mode::Drive && !self.is_front(&w)? {
            return Err(Error::Stale("pencere onde degil; pencere_sec kullan".into()));
        }
        Ok(w)
    }

    fn prepare(&self, run: &Run, a: &Action, pointer: bool) -> Result<Ready> {
        let drive = self.mode() == Mode::Drive;
        let background = self.mode() == Mode::Background;
        if background && self.cfg.only_app.is_none() {
            return Err(Error::Blocked("arka plan kipi icin once yerelde bir uygulama secilmeli".into()));
        }
        let no_background = || match background {
            true => Err(Error::Unsupported("arka plan kipinde fare, klavye ve pencere degistirme yok".into())),
            false => Ok(()),
        };
        let mut r = Ready::default();
        match a {
            Action::OpenApp { name } => {
                no_background()?;
                if !self.app_ok(name) {
                    return Err(Error::Blocked("yalniz secili uygulama kullanilabilir".into()));
                }
                return Ok(r);
            }
            Action::OpenUrl { .. } => {
                no_background()?;
                if self.cfg.only_app.is_some() {
                    return Err(Error::Blocked("tek uygulama seciliyken adres acilamaz".into()));
                }
                return Ok(r);
            }
            Action::FocusWindow { hwnd } => {
                no_background()?;
                let w = self.parts.desktop.windows()?.into_iter().find(|w| w.hwnd == *hwnd && self.allowed(w));
                let w = w.ok_or_else(|| Error::NotFound("boyle izinli bir pencere yok".into()))?;
                not_elevated(&w)?;
                r.window = Some(w);
                return Ok(r);
            }
            _ => {}
        }

        let snap = run.snap.as_deref().ok_or_else(|| Error::Stale("ekran_id gecersiz".into()))?;
        let seen = snap.window.as_ref().ok_or_else(|| Error::Stale("bu bakista pencere yok".into()))?;
        let w = self.live_window(seen)?;
        let refind = |no: u32| -> Result<Element> {
            let old = snap.elements.iter().find(|e| e.no == no);
            let live = self.refind(old.ok_or_else(|| Error::NotFound(format!("{no} numarali oge yok")))?)?;
            match live.enabled {
                true => Ok(live),
                false => Err(Error::Unsupported("oge devre disi".into())),
            }
        };
        let choose = |e: &Element, want: &[ElementAct]| want.iter().copied().find(|x| e.acts.contains(x));
        // Koordinatlar eski konuma goredir: pencere oynadiysa gecersiz.
        let still = || match w.rect == seen.rect {
            true => Ok(()),
            false => Err(Error::Stale("pencere tasindi ya da boyutu degisti".into())),
        };
        match a {
            Action::ClickElement { no, button, count } => {
                let live = refind(*no)?;
                if *button == Button::Left && *count == 1 && !pointer {
                    // Satirda Invoke cift tik gibidir (dosyayi acar); tek tik yalniz secer.
                    r.semantic = match live.role.as_str() {
                        "row" | "cell" => choose(&live, &[ElementAct::Select]),
                        _ => choose(&live, &[ElementAct::Invoke, ElementAct::Toggle, ElementAct::Select]),
                    };
                }
                if r.semantic.is_none() {
                    no_background()?;
                    r.points.push(centre(&live)?);
                }
                r.live = Some(live);
            }
            Action::SetText { no, .. } => {
                let live = refind(*no)?;
                r.semantic = choose(&live, &[ElementAct::SetValue]);
                if r.semantic.is_none() && !editable(&live) {
                    return Err(Error::Unsupported("bu oge bir metin alani degil".into()));
                }
                if r.semantic.is_none() {
                    no_background()?;
                    r.points.push(centre(&live)?);
                }
                r.live = Some(live);
            }
            Action::ClickPoint { x, y, .. } => {
                no_background()?;
                still()?;
                r.live = self.seen_at(snap, *x, *y)?;
                known(run.sent, r.live.as_ref())?;
                r.points.push((*x, *y));
            }
            Action::Drag { from, to } => {
                no_background()?;
                still()?;
                for (x, y) in [*from, *to] {
                    let e = self.seen_at(snap, x, y)?;
                    known(run.sent, e.as_ref())?;
                    r.seen.extend(e);
                }
                r.points.extend([*from, *to]);
            }
            Action::Scroll { at, .. } => {
                no_background()?;
                if at.is_some() {
                    still()?;
                }
                // Imlec baska bir pencerede olabilir: her zaman bu pencerenin icinden kaydir.
                r.points.push(at.unwrap_or_else(|| w.rect.center()));
            }
            Action::Type { .. } | Action::Key { .. } => {
                no_background()?;
                if let (Action::Key { combo }, Some(_)) = (a, &self.cfg.only_app) {
                    if leaves_app(combo) {
                        return Err(Error::Blocked("bu kisayol secili uygulamanin disina cikar".into()));
                    }
                }
                // Deneme/rehberde odak baska uygulamada olabilir: bakma.
                if drive || self.is_front(&w)? {
                    r.focused = self.focus_in(&w)?;
                }
            }
            _ => unreachable!("yukarida islendi"),
        }
        for &(x, y) in &r.points {
            if !w.rect.contains(x, y) {
                return Err(Error::Stale("nokta pencerenin disinda".into()));
            }
            // Deneme/rehberde canli noktaya bakilmaz: ustte baska uygulama olabilir.
            if drive {
                r.hits.push(self.hit(&w, x, y)?);
            }
        }
        if drive && run.sent {
            // Partide once girdi gitti: noktada hala modelin gordugu oge olmali.
            let expect: Vec<&Element> = match a {
                Action::ClickPoint { .. } => r.live.iter().collect(),
                _ => r.seen.iter().collect(),
            };
            for (e, h) in expect.into_iter().zip(&r.hits) {
                let (o, i) = (e.rect, h.el.rect);
                let inside = h.el.hwnd == e.hwnd
                    && i.x >= o.x
                    && i.y >= o.y
                    && i.x + i.w <= o.x + o.w
                    && i.y + i.h <= o.y + o.h;
                if key(&h.el) != key(e) && !inside {
                    return Err(Error::Stale("onceki adimdan sonra noktada baska bir oge var".into()));
                }
            }
        }
        r.window = Some(w);
        Ok(r)
    }

    fn refind(&self, old: &Element) -> Result<Element> {
        let live = self.parts.elements.refind(old)?;
        let same = live.hwnd == old.hwnd
            && live.role == old.role
            && live.name == old.name
            && live.password == old.password;
        match same {
            true => Ok(live),
            false => Err(Error::Stale("oge degisti".into())),
        }
    }

    /// Modelin o noktada gordugu en kucuk oge hala orada mi?
    fn seen_at(&self, snap: &Snapshot, x: i32, y: i32) -> Result<Option<Element>> {
        let old = snap
            .elements
            .iter()
            .filter(|e| e.rect.contains(x, y) && !container(e))
            .min_by_key(|e| e.rect.w as i64 * e.rect.h as i64);
        let Some(old) = old else { return Ok(None) };
        let live = self.refind(old)?;
        if !live.rect.contains(x, y) {
            return Err(Error::Stale("oge yerinden oynadi".into()));
        }
        Ok(Some(live))
    }

    /// Noktaya basilinca girdiyi gercekten alacak oge; hedef pencerenin ya da onun acilir
    /// penceresinin olmali. Ayni surec yetmez: gorev cubugu ile Dosya Gezgini ayni surectir.
    fn hit(&self, w: &WindowInfo, x: i32, y: i32) -> Result<Hit> {
        let el = self.parts.elements.at_point(x, y)?;
        let el = el.ok_or_else(|| Error::Stale("noktada ne oldugu dogrulanamadi".into()))?;
        if el.hwnd == w.hwnd {
            return Ok(Hit { el, popup: None });
        }
        let covered = || Error::Stale("noktanin ustunde baska bir pencere var".into());
        if !self.popups.as_ref().is_some_and(|f| f(el.hwnd, w.hwnd)) {
            return Err(covered());
        }
        // refresh sureci de denetler: acilir pencere listede olmasa bile bilgisi boyle gelir.
        let t = self.parts.desktop.refresh(&WindowInfo { hwnd: el.hwnd, ..w.clone() }).map_err(|_| covered())?;
        if t.hwnd != el.hwnd || !same_owner(&t, w) || !self.allowed(&t) {
            return Err(covered());
        }
        not_elevated(&t)?;
        Ok(Hit { el, popup: Some(t) })
    }

    /// Odaktaki oge; baska penceredeyse Stale.
    fn focus_in(&self, w: &WindowInfo) -> Result<Option<Element>> {
        match self.parts.elements.focused()? {
            Some(f) if f.hwnd != w.hwnd => Err(Error::Stale("odak baska bir pencerede".into())),
            f => Ok(f),
        }
    }

    fn send(&self, run: &mut Run, a: &Action, p: &Ready) -> Result<()> {
        let Parts { input, elements, desktop, stop, .. } = &self.parts;
        let point = p.points.first().copied();
        let at = || point.ok_or_else(|| Error::Stale("nokta yok".into()));
        let before = std::mem::replace(&mut run.sent, true);
        match a {
            Action::ClickElement { button, count, .. } => match (p.semantic, &p.live) {
                (Some(act), Some(e)) => elements.act(stop, e, act, None).inspect_err(|e| {
                    if matches!(e, Error::Unsupported(_)) {
                        run.sent = before;
                    }
                    if matches!(e, Error::Timeout | Error::Os(_)) {
                        run.note = Some(
                            "sonuç belirsiz, basılmış olabilir: önce ekrana bak, körlemesine tekrarlama".into(),
                        );
                    }
                }),
                _ => at().and_then(|(x, y)| input.click(stop, x, y, *button, *count)),
            },
            Action::ClickPoint { x, y, button, count } => input.click(stop, *x, *y, *button, *count),
            Action::SetText { text, .. } => {
                let e = p.live.as_ref().ok_or_else(|| Error::Stale("oge yok".into()))?;
                if let Some(act) = p.semantic {
                    return elements.act(stop, e, act, Some(text));
                }
                if e.acts.contains(&ElementAct::Focus) {
                    elements.act(stop, e, ElementAct::Focus, None)?;
                } else {
                    let (x, y) = at()?;
                    input.click(stop, x, y, Button::Left, 1)?;
                }
                self.guard(run)?;
                // Tumunu secmeden once pencere onde ve odak gercekten o alanda olmali.
                let w = p.window.as_ref().ok_or_else(|| Error::Stale("pencere yok".into()))?;
                if e.runtime_id.is_empty() {
                    return Err(Error::Stale("alanin kimligi yok, odak dogrulanamaz".into()));
                }
                self.still_focused(w, Some(e))?;
                input.key(stop, "ctrl+a")?;
                if text.is_empty() {
                    self.guard(run)?;
                    self.still_focused(w, Some(e))?;
                    return input.key(stop, "delete");
                }
                self.type_chunks(run, w, Some(e), text)
            }
            Action::Type { text } => {
                let w = p.window.as_ref().ok_or_else(|| Error::Stale("pencere yok".into()))?;
                self.type_chunks(run, w, p.focused.as_ref(), text)
            }
            Action::Key { combo } => input.key(stop, combo),
            Action::Scroll { dx, dy, .. } => input.scroll(stop, *dx, *dy, point),
            Action::Drag { from, to } => input.drag(stop, *from, *to),
            Action::OpenApp { name } => desktop.open_app(name),
            Action::OpenUrl { url } => desktop.open_url(url),
            Action::FocusWindow { .. } => {
                let w = p.window.as_ref().ok_or_else(|| Error::Stale("pencere yok".into()))?;
                desktop.focus(w)
            }
            Action::Wait { .. } => Ok(()),
        }
    }

    /// Pencere hala onde ve odak hala degerlendirilen ogede mi?
    fn still_focused(&self, w: &WindowInfo, target: Option<&Element>) -> Result<()> {
        self.live_window(w)?;
        let now = self.focus_in(w)?;
        match now.as_ref().map(key) == target.map(key) {
            true => Ok(()),
            false => Err(Error::Stale("odak baska bir ogede".into())),
        }
    }

    /// Yalniz `ogret` icin dar ve ayri parola yolu; MCP ve modeller bu yola erisemez.
    /// Her kucuk parcadan once kip, durdurma, pencere, parola alani ve ek site dogrulamasi yenilenir.
    /// Parola hicbir gunluge ya da hata iletisine yazilmaz; pano hic kullanilmaz.
    pub fn type_verified_password(
        &self,
        window: &WindowInfo,
        expected: &Element,
        secret: &str,
        cancel: &Cancel,
        verify_extra: &dyn Fn() -> Result<()>,
    ) -> Result<()> {
        let _run = lock(&self.run);
        let _busy = Busy::new(&self.busy);
        if self.mode() != Mode::Drive {
            return Err(Error::Blocked("parola yalniz surus kipinde yazilir".into()));
        }
        if secret.is_empty() || secret.chars().count() > 256 || secret.chars().any(char::is_control) {
            return Err(Error::Unsupported("parola bicimi gecersiz".into()));
        }
        let run = Run { snap: None, base: self.parts.stop.epoch(), cancel, sent: false, note: None };
        let dogrula = || -> Result<WindowInfo> {
            self.guard(&run)?;
            let w = self.live_window(window)?;
            not_elevated(&w)?;
            if !self.allowed(&w) {
                return Err(Error::Blocked("bu pencereye parola yazilamaz".into()));
            }
            let now = self.focus_in(&w)?.ok_or_else(|| Error::Stale("odakta oge yok".into()))?;
            if key(&now) != key(expected) {
                return Err(Error::Stale("odak baska bir ogede".into()));
            }
            if !now.password {
                return Err(Error::Blocked("odaktaki alan artik parola alani degil".into()));
            }
            verify_extra()?;
            Ok(w)
        };
        let _ = dogrula()?;
        let mut acting = Acting::new(self);
        lock(&self.state).latest = None;
        let chars: Vec<char> = secret.chars().collect();
        for parca in chars.chunks(4) {
            if let Err(e) = dogrula() {
                acting.failed = true;
                return Err(e);
            }
            let mut s: String = parca.iter().collect();
            let r = self.parts.input.type_secret(&self.parts.stop, &s);
            unsafe {
                for b in s.as_bytes_mut() {
                    std::ptr::write_volatile(b, 0);
                }
            }
            std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
            if let Err(e) = r {
                acting.failed = true;
                return Err(e);
            }
        }
        Ok(())
    }

    /// Metin parca parca gider; her parcadan once iptal, durdurma, pencere ve odak denetlenir.
    /// Enter ve Tab odagi tasiyabilir: parca onlarda biter.
    fn type_chunks(&self, run: &mut Run, w: &WindowInfo, target: Option<&Element>, text: &str) -> Result<()> {
        let chars: Vec<char> = text.replace("\r\n", "\n").replace('\r', "\n").chars().collect();
        let mut done = 0;
        while done < chars.len() {
            let rest = &chars[done..];
            let key_at = rest.iter().take(CHUNK).position(|c| matches!(c, '\n' | '\t'));
            let part = &rest[..key_at.map_or(CHUNK.min(rest.len()), |i| i + 1)];
            let r = self
                .guard(run)
                .and_then(|_| self.still_focused(w, target))
                .and_then(|_| self.parts.input.type_text(&self.parts.stop, &part.iter().collect::<String>()));
            if let Err(e) = r {
                run.note = Some(format!("metin yarım kalmış olabilir: {done}/{} karakter gönderildi", chars.len()));
                return Err(e);
            }
            done += part.len();
            if key_at.is_some() && done < chars.len() {
                std::thread::sleep(FOCUS_LAG);
            }
        }
        Ok(())
    }
}

/// Partide once girdi gittiyse yalniz taninan ogenin ustundeki koordinat gecerlidir.
fn known(sent: bool, e: Option<&Element>) -> Result<()> {
    match sent && e.is_none() {
        true => Err(Error::Stale("onceki adim ekrani degistirmis olabilir; bu nokta icin yeniden bak".into())),
        false => Ok(()),
    }
}

fn not_elevated(w: &WindowInfo) -> Result<()> {
    match w.elevated {
        true => Err(Error::Blocked(
            "bu pencere yonetici yetkisiyle calisiyor; buraya girdi gonderilemez, kullanici kendisi yapmali".into(),
        )),
        false => Ok(()),
    }
}

fn centre(e: &Element) -> Result<(i32, i32)> {
    match e.rect.is_empty() {
        true => Err(Error::Stale("oge ekranda gorunmuyor".into())),
        false => Ok(e.rect.center()),
    }
}

fn fail(s: &mut StepResult, e: Error, note: Option<String>) {
    s.message = match note {
        Some(n) => format!("{e} ({n})"),
        None => e.to_string(),
    };
    s.status = StepStatus::Failed(e);
}
