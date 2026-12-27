//! Eylem dongusu: her adimda durdurma -> pencere -> oge -> risk -> onay -> yeniden dogrulama -> girdi.
use crate::fren::{Biten, Gecit, Gonderim};
use crate::gunluk::{reason, Reason};
use crate::metin::escape;
use crate::*;
use std::collections::VecDeque;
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
const WAIT_MIN: Duration = Duration::from_millis(900);
/// Partinin sonundaki bekleme en cok bu kadar surer.
const WAIT_LAST: Duration = Duration::from_millis(4000);
/// Yeni icerigin geldigi ogelerden anlasilmiyorsa (`dolu`) bundan once bitmez.
const WAIT_MIN_SLOW: Duration = Duration::from_millis(1500);
/// Hedef yeniden aranmadan once tazelenen arayuzun oturmasi icin.
const RENEW_WAIT: Duration = Duration::from_millis(100);
/// Beklerken ekrana bakma araligi.
const WAIT_STEP: Duration = Duration::from_millis(150);
/// Degisen ekran bu kadar sabit kalinca durulmus sayilir (imlec ~530 ms'de bir yanip soner).
const WAIT_CALM: Duration = Duration::from_millis(500);
const WAIT_CALM_SLOW: Duration = Duration::from_millis(700);
/// Imlecin tam bir yanip sonmesi bu sureye sigar.
const WAIT_BLINK: Duration = Duration::from_millis(1200);
/// Video gibi hic durulmayan ekranda ogeler de izlenir: yeni sayfanin ogeleri bu kadar ayni kalirsa
/// yuklenmis sayilir.
const LIST_CALM: Duration = Duration::from_millis(600);
const LIST_FROM: Duration = Duration::from_millis(600);
const LIST_CALM_SLOW: Duration = Duration::from_millis(900);
const LIST_FROM_SLOW: Duration = Duration::from_millis(1100);
const LIST_BUDGET: Duration = Duration::from_millis(250);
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
            lock(self.state).forget();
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
    /// Modelin gordugu ekran ve ondan gidip gelen halleri (yanip sonen imlec): bunlar ilerleme sayilmaz.
    old: Vec<Look>,
    /// Yeni ekrandan son ornekler.
    recent: VecDeque<(Instant, Look)>,
    last: Option<Look>,
    /// Son ekranin art arda kac ornekte goruldugu.
    count: u32,
}
impl Calm {
    /// `before`: modelin son gordugu ekran; yoksa ilk ornek onun yerine gecer.
    fn new(before: Option<Look>) -> Self {
        Calm { old: before.into_iter().collect(), recent: VecDeque::new(), last: None, count: 0 }
    }
    /// Son ekran, yeni bir ekran olarak ne kadardir sabit?
    fn still(&self, now: Instant) -> Duration {
        let Some(k) = self.last.filter(|_| self.count >= WAIT_SAMPLES) else { return Duration::ZERO };
        self.recent.iter().rev().take_while(|(_, x)| *x == k).last().map_or(Duration::ZERO, |(t, _)| now - *t)
    }
    /// Yeni ornek; `None` yakalanamadi demektir ve sabit kalma suresini sifirlar.
    fn add(&mut self, look: Option<Look>) -> bool {
        self.add_at(look, Instant::now())
    }
    fn add_at(&mut self, look: Option<Look>, now: Instant) -> bool {
        let Some(k) = look else {
            self.count = 0;
            self.recent.clear();
            return false;
        };
        self.count = if self.last == Some(k) { self.count + 1 } else { 1 };
        self.last = Some(k);
        if self.old.is_empty() {
            self.old.push(k);
        }
        if self.old.contains(&k) {
            for (_, x) in self.recent.drain(..) {
                if !self.old.contains(&x) {
                    self.old.push(x);
                }
            }
            return false;
        }
        self.recent.push_back((now, k));
        while self.recent.get(1).is_some_and(|(t, _)| now - *t >= WAIT_BLINK) {
            self.recent.pop_front();
        }
        if self.still(now) >= WAIT_CALM_SLOW {
            return true;
        }
        // Yalniz iki hal arasinda gidip geliyorsa imlectir, ekran durulmustur.
        let looks = || self.recent.iter().map(|(_, x)| *x);
        let other = looks().find(|x| *x != k);
        let turns = looks().zip(looks().skip(1)).filter(|(a, b)| a != b).count();
        now - self.recent[0].0 >= WAIT_BLINK && turns >= 2 && looks().all(|x| x == k || Some(x) == other)
    }
}

/// Ogelerin rol ve adlarinin ozeti. Rakamlar atilir: sure sayaci sayfanin degistigini gostermez.
fn signature(list: &[Element]) -> Option<u64> {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for e in list {
        e.role.hash(&mut h);
        e.name.chars().filter(|c| !c.is_ascii_digit()).for_each(|c| c.hash(&mut h));
        0u8.hash(&mut h);
    }
    (!list.is_empty()).then(|| h.finish())
}

/// Yeni icerik gelmis gorunuyor mu? Iskelette oge azdir ya da eskisiyle aynidir; o zaman uzun sureler gecer.
fn dolu(eski: &[Element], yeni: &[Element]) -> bool {
    const YUKLENIYOR: &[&str] = &["yükleniyor", "yüklenmesini durdur", "loading", "lütfen bekle", "please wait"];
    /// Baslik ve adres gibi birkac degisiklik icerik sayilmaz.
    const YENI: usize = 5;
    let bilinen: std::collections::HashSet<_> = eski.iter().map(|e| (&e.role, &e.name)).collect();
    let fark = yeni.iter().filter(|e| !e.name.trim().is_empty() && !bilinen.contains(&(&e.role, &e.name))).count();
    fark >= YENI
        && yeni.len() * 4 >= eski.len() * 3
        && !yeni.iter().any(|e| {
            // "YÜKLENİYOR" kuculunce i'nin noktasi ayri karakter kalir.
            let ad = e.name.to_lowercase().replace('\u{307}', "");
            YUKLENIYOR.iter().any(|y| ad.contains(y))
        })
}

/// Beklerken bakilan ogeler: ozetleri ve `dolu` olup olmadiklari.
type Bakis = Option<(u64, bool)>;

struct Run<'a> {
    snap: Option<Arc<Snapshot>>,
    base: u64,
    cancel: &'a Cancel,
    /// Masaustune bir sey gonderildi (ya da gonderilmis olabilir).
    sent: bool,
    /// Yurutulen adim partinin sonuncusu.
    last: bool,
    /// Sondaki bekleme ekrani izledi: hala oynuyor mu? Yeniden durulma beklenmez.
    izlendi: Option<bool>,
    note: Option<String>,
    /// Model son bakisa degil oncekine dayaniyor.
    older: bool,
    /// Hedef tazelendi ya da bakis eski: koordinat yalniz taninan ogenin ustunde gecerlidir.
    strict: bool,
    /// Bu adimda hedef bir kez yenilendi.
    renewed: bool,
    /// Modelin cagrisinda gorev numarasi; `None` ise tekrar freni yok.
    fren: Option<u64>,
    /// Son hatayi fren verdi.
    kesildi: bool,
}

/// Gostergenin yolu eylemi en cok bu kadar geciktirir.
const GLIDE_MAX: Duration = Duration::from_millis(1000);

/// Adim bitince (hata ve panikte de) gosterimi kaldirir.
struct Shown<'a>(&'a PointerFn);
impl Drop for Shown<'_> {
    fn drop(&mut self) {
        (self.0)(None);
    }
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

fn by_focus(a: &Action) -> bool {
    matches!(a, Action::Type { .. } | Action::Key { .. })
}

fn focus_of(s: &Snapshot) -> Option<&Element> {
    s.elements.iter().find(|e| e.focused && !container(e) && !e.runtime_id.is_empty())
}

/// Adimin hedefi olabilecek ogeler: numarasi verilen ya da noktanin altindaki.
fn wanted(a: &Action, e: &Element) -> bool {
    let under = |(x, y): (i32, i32)| e.rect.contains(x, y) && !container(e);
    match a {
        Action::ClickElement { no, .. } | Action::SetText { no, .. } => e.no == *no,
        Action::ClickPoint { x, y, .. } => under((*x, *y)),
        Action::Drag { from, to } => under(*from) || under(*to),
        Action::Scroll { at: Some(at), .. } => under(*at),
        _ => false,
    }
}

/// Ekranda gosterilen kisa ad: (ne yapiyor, neye). Yazilan metin, adres ve parola alaninin adi verilmez.
fn cue<'a>(a: &'a Action, p: &'a Ready) -> (std::borrow::Cow<'static, str>, Option<&'a str>) {
    let target = p.live.as_ref().or(p.hits.first().map(|h| &h.el));
    let name = target.filter(|e| !e.password).map(|e| e.name.as_str());
    match a {
        Action::ClickElement { button, count, .. } | Action::ClickPoint { button, count, .. } => {
            let verb = match (button, count) {
                (Button::Right, _) => "Sağ tıklıyor",
                (Button::Middle, _) => "Orta tuşla tıklıyor",
                (_, 1) => "Tıklıyor",
                (_, 2) => "Çift tıklıyor",
                _ => "Üç kez tıklıyor",
            };
            (verb.into(), name)
        }
        Action::SetText { .. } | Action::Type { .. } => ("Yazıyor".into(), None),
        Action::Key { combo } => (key_label(combo).into(), None),
        Action::Scroll { .. } => ("Kaydırıyor".into(), None),
        Action::Drag { .. } => ("Sürüklüyor".into(), None),
        Action::OpenApp { name } => ("Açıyor".into(), Some(name)),
        Action::OpenUrl { .. } => ("Adres açıyor".into(), None),
        Action::FocusWindow { .. } => ("Pencereye geçiyor".into(), None),
        Action::Wait { .. } => ("Bekliyor".into(), None),
    }
}

/// "ctrl+s" -> "Ctrl+S". Tek basina karakter yazilan metnin parcasi olabilir: gosterilmez.
fn key_label(combo: &str) -> String {
    let parts: Vec<&str> = combo.split('+').map(str::trim).filter(|p| !p.is_empty()).collect();
    let shortcut = parts.iter().rev().skip(1).any(|p| !p.eq_ignore_ascii_case("shift"));
    if !shortcut && parts.last().is_none_or(|p| p.chars().count() == 1) {
        return "Tuşa basıyor".into();
    }
    let up = |p: &&str| {
        let mut c = p.chars();
        c.next().map_or(String::new(), |f| f.to_ascii_uppercase().to_string() + c.as_str())
    };
    parts.iter().map(up).collect::<Vec<_>>().join("+")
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

    /// `o`, ayni ogenin fareyle basilacak hali mi? Ustune baska pencere acildiysa degildir.
    fn ayni_dugme(&self, o: &Ready) -> bool {
        let duz = |r: &Ready| Ready { window: r.window.clone(), live: r.live.clone(), focused: r.focused.clone(), ..Default::default() };
        o.live.is_some() && o.hits.iter().all(|h| h.popup.is_none()) && duz(self).same(&duz(o))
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
    let low = crate::fren::tus_adi(combo);
    let k: Vec<&str> = low.split('+').collect();
    let has = |names: &[&str]| k.iter().any(|p| names.contains(p));
    has(&["win", "lwin", "rwin", "windows", "super", "meta", "cmd"])
        || (has(&["alt", "lalt", "ralt", "menu"]) && has(&["tab", "esc", "escape"]))
        || (has(&["ctrl", "control", "lctrl", "rctrl"]) && has(&["esc", "escape"]))
}

#[cfg(test)]
#[test]
fn uygulamadan_cikaran_tuslar_turkce_adla_da_taninir() {
    for k in ["alt+tab", "alt+sekme", "option+tab", "kontrol+kaçış", "ctrl+esc", "WİN+r", "w_in+s", "lwin"] {
        assert!(leaves_app(k), "{k}");
    }
    for k in ["ctrl+s", "sekme", "alt+left", "kaçış"] {
        assert!(!leaves_app(k), "{k}");
    }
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
        self.eyle(id, actions, opts, false)
    }

    /// Modelin adimlari: ayni ekranda ise yaramayan tekrar ve ikinci gonderim durdurulur.
    pub(crate) fn act_frenli(&self, id: Option<u64>, actions: Vec<Action>, opts: &ActOptions) -> ActOutcome {
        self.eyle(id, actions, opts, true)
    }

    fn eyle(&self, id: Option<u64>, actions: Vec<Action>, opts: &ActOptions, frenli: bool) -> ActOutcome {
        let _run = lock(&self.run);
        let _busy = Busy::new(&self.busy);
        let start = Instant::now();
        let (snap, older) = self.snapshot_or_older(id).map_or((None, false), |(s, o)| (Some(s), o));
        let mut run = Run {
            snap,
            base: self.parts.stop.epoch(),
            cancel: &opts.cancel,
            sent: false,
            last: false,
            izlendi: None,
            note: None,
            older,
            strict: older,
            renewed: false,
            fren: (frenli && self.sends()).then(|| lock(&self.fren).gorev()),
            kesildi: false,
        };
        // Uygulama acma gibi adimlar ekran_id tasimaz; karsilastirma son bakisla yapilir.
        let once = run.fren.and_then(|_| run.snap.clone().or_else(|| self.son_bakis()));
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
        let mut early = if actions.len() > MAX_ACTIONS {
            Some((0, Error::Unsupported(format!("bir cagrida en cok {MAX_ACTIONS} adim"))))
        } else {
            actions.iter().enumerate().find_map(|(i, a)| {
                let known = || match run.snap.as_deref() {
                    _ if !needs_snapshot(a) => Ok(()),
                    // Eski bakista odak bilinmiyorsa yazinin nereye gidecegi dogrulanamaz. Once partinin
                    // kendi adimi calisacaksa odagi o belirler.
                    Some(s) if !older || !by_focus(a) || focus_of(s).is_some() => Ok(()),
                    Some(_) if actions[..i].iter().any(|b| !matches!(b, Action::Wait { .. })) => Ok(()),
                    _ => self.snapshot(id).map(|_| ()),
                };
                validate(a).and_then(|_| known()).err().map(|e| (i, e))
            })
        };
        // Durdurma ve duraklatma frenden once gelir: kendi hatalarini `step` soyler.
        if run.fren.is_some() && early.is_none() && self.guard(&run).is_ok() {
            if let Err((kod, neden)) = lock(&self.fren).basla(run.base, once.as_deref(), &actions) {
                self.log.fren(kod);
                run.kesildi = true;
                early = Some((0, Error::Blocked(neden)));
            }
        }
        let mut waited = false;
        if let Some((i, e)) = early {
            fail(&mut steps[i], e, None);
            self.log.step(&steps[i], false);
        } else {
            let mut acting = self.sends().then(|| Acting::new(self));
            for (i, (a, out)) in actions.iter().zip(steps.iter_mut()).enumerate() {
                let t = Instant::now();
                run.last = i + 1 == actions.len();
                run.note = None;
                run.renewed = false;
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
                self.log.step(out, run.renewed || run.older);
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
        let mut hareketli = false;
        // Durdurma, duraklatma ya da iptalden sonra ne durulma beklenir ne ekrana bakilir.
        if (run.sent || waited || was_stale) && self.guard(&run).is_ok() {
            if run.sent {
                lock(&self.state).forget();
            }
            let snap = run.snap.as_deref();
            let hwnd = snap.and_then(|s| s.window.as_ref()).map(|w| w.hwnd);
            let pick = || self.next_pick(snap);
            if let Some(oynuyor) = run.izlendi {
                hareketli = oynuyor;
            } else if run.sent {
                let t = Instant::now();
                hareketli = !self.settle(&pick(), hwnd.zip(snap.and_then(|s| s.hash)), &|| self.guard(&run).is_ok());
                settle_ms = t.elapsed().as_millis() as u64;
            }
            let edge = snap.map_or(self.cfg.max_edge, |s| s.max_edge);
            if self.guard(&run).is_ok() {
                observation = self.look(pick(), id, opts.image, edge).ok();
            }
        }
        if run.sent && observation.is_none() {
            // Ekran degisti ama yeni bakis yok: eski numaralar artik kullanilamaz.
            lock(&self.state).forget();
        }
        if let Some(gorev) = run.fren {
            let sonra = observation.as_ref().and_then(|_| self.son_bakis());
            let hata = steps.iter().find_map(|s| match &s.status {
                StepStatus::Failed(e) => Some((s.index, e)),
                _ => None,
            });
            let uyari = lock(&self.fren).bitti(Biten {
                gorev,
                actions: &actions,
                once: once.as_deref(),
                sonra: sonra.as_deref(),
                hata,
                fren: run.kesildi,
                hareketli,
            });
            if actions.iter().any(|a| !matches!(a, Action::Wait { .. })) {
                self.iz_ekle(gorev, once.as_deref(), &actions, hata.is_some(), run.sent);
            }
            let i = hata.map_or(steps.len().saturating_sub(1), |h| h.0);
            if let (Some((kod, metin)), Some(s)) = (uyari, steps.get_mut(i)) {
                self.log.fren(kod);
                s.message = format!("{} ({metin})", s.message);
            }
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
            let sinir = WAIT_LAST.as_millis() as u64;
            let text = match early {
                Some(d) => format!("ekran duruldu, {} ms'de bitti", d.as_millis()),
                None if run.last && *ms as u64 > sinir => format!("{ms} ms yerine {sinir} ms beklendi, ekran durulmadı ya da değişmedi; gerekirse yeniden bekle"),
                None => "tamam".into(),
            };
            return Ok((StepStatus::Done, text));
        }
        let mut pointer = false;
        let mut shown = None;
        // Izin verildi ama dugmenin kendi eylemi yokmus: fareye donerken ayni soru yinelenmez.
        let mut onayli: Option<(String, Ready)> = None;
        loop {
            // Onaydan once, girdi gonderilmeden: degisen hedef burada bir kez yenilenebilir.
            let mut p = match self.prepare(run, a, pointer) {
                Err(e) if !pointer && !run.renewed && self.renew(run, a, &e)? => {
                    run.renewed = true;
                    self.prepare(run, a, pointer)?
                }
                r => r?,
            };
            let (mut risk, mut siradan) = self.risk_of(a, &p);
            if let Risk::Block(why) = risk {
                return Err(Error::Blocked(why));
            }
            let gonderim = self.gonderim(run, a, &p, &risk);
            let mut yine = None;
            if let Some(g) = &gonderim {
                match lock(&self.fren).gecit(g) {
                    Gecit::Serbest => {}
                    Gecit::Dur(neden) => {
                        self.log.fren("gonderilmis");
                        run.kesildi = true;
                        return Err(Error::Blocked(neden.into()));
                    }
                    Gecit::Sor(neden) => {
                        self.log.fren("gonderim_soruldu");
                        yine = Some(neden);
                        (risk, siradan) = yine_sor((risk, siradan), yine);
                    }
                }
            }
            if !self.sends() {
                if self.mode() == Mode::Guide {
                    self.point(a, &p, false);
                }
                let ask = if matches!(risk, Risk::Confirm(_)) { " (onay gerekir)" } else { "" };
                return Ok((StepStatus::Planned, format!("yapılmadı, plan: {}{ask}", describe(a, &p))));
            }
            // Gosterge hedefe varinca basilir. Yol boyunca ekran degismis olabilir: her sey bastan denetlenir.
            if risk == Risk::Allow && shown.is_none() {
                self.guard(run)?;
                let way = self.point(a, &p, true).map(|(s, way)| {
                    shown = Some(s);
                    way
                });
                // Yazida ve kisayolda basilacak nokta yoktur; gosterge yolunu yazarken tamamlar.
                let nokta = !matches!(a, Action::Type { .. } | Action::Key { .. } | Action::SetText { .. });
                if let Some(way) = way.filter(|w| nokta && !w.is_zero()) {
                    let end = Instant::now() + way;
                    while let Some(left) = end.checked_duration_since(Instant::now()).filter(|d| !d.is_zero()) {
                        std::thread::sleep(left.min(TICK));
                        self.guard(run)?;
                    }
                    continue;
                }
            }
            let mut izinli = None;
            if let Risk::Confirm(why) = risk {
                self.iz_birak();
                if !onayli.as_ref().is_some_and(|(n, o)| *n == why && o.ayni_dugme(&p)) {
                    p = self.confirmed(run, a, p, (&why, siradan), yine, pointer)?;
                }
                izinli = Some(why);
            }
            self.guard(run)?;
            if shown.is_none() {
                shown = self.point(a, &p, true).map(|s| s.0);
            }
            match self.send(run, a, &p) {
                // Yalniz "hic yapilmadi" demek olan Unsupported fareye doner; her sey yeniden denetlenir.
                Err(Error::Unsupported(_))
                    if matches!(a, Action::ClickElement { .. })
                        && p.semantic.is_some()
                        && self.mode() == Mode::Drive =>
                {
                    pointer = true;
                    onayli = izinli.map(|n| (n, p));
                    self.guard(run)?;
                }
                r => {
                    // Belirsiz hata da gonderilmis sayilir: ikinci kez gitmesindense kullanici baksin.
                    let gitti = r.is_ok() || gonderim.is_some() && matches!(r, Err(Error::Timeout | Error::Os(_)));
                    if let (Some(gorev), true) = (run.fren, gitti) {
                        lock(&self.fren).yapildi(gorev, a, hedef(&p), gonderim);
                    } else if let (Some(gorev), Err(Error::Stale(_) | Error::Timeout | Error::Os(_))) = (run.fren, &r) {
                        lock(&self.fren).yazilmis_olabilir(gorev, a);
                    }
                    return r.map(|_| (StepStatus::Done, "tamam".into()));
                }
            }
        }
    }

    fn gonderim(&self, run: &Run, a: &Action, p: &Ready, risk: &Risk) -> Option<Gonderim> {
        let Risk::Confirm(neden) = risk else { return None };
        run.fren.filter(|_| self.sends())?;
        lock(&self.fren).gonderim(a, neden, p.window.as_ref(), hedef(p), p.focused.as_ref(), run.snap.as_deref())
    }

    /// En cok `max` bekler. Ekran beklerken degisip durulursa gecen sureyi dondurur, yoksa `None`.
    fn wait(&self, run: &mut Run, max: Duration) -> Result<Option<Duration>> {
        let start = Instant::now();
        // Ardindan is yoksa sessiz ekran uzun beklenmez: model yeni ekrani gorup isterse yine bekler.
        let max = if run.last { max.min(WAIT_LAST) } else { max };
        let pick = self.next_pick(run.snap.as_deref());
        // Sondaki beklemede olcu modelin son gordugu ekrandir: yukleme model dusunurken bitmis olabilir.
        let seen = match &run.snap {
            _ if !run.last => None,
            None if !run.sent => self.son_bakis(),
            s => s.clone(),
        };
        let watch = (max > WAIT_MIN).then(|| self.watcher(seen.clone()));
        let before = seen.as_deref().and_then(|s| s.window.as_ref().map(|w| w.hwnd).zip(s.hash));
        let mut calm = Calm::new(before);
        let eski_liste = seen.as_deref().and_then(|s| signature(&s.elements));
        let mut liste: Option<(u64, Instant, u32)> = None;
        // Yakalamasi suren pencere ve sonraki bakis ani.
        let mut asked: Option<isize> = None;
        let mut next = start;
        while let Some(left) = max.checked_sub(start.elapsed()).filter(|d| !d.is_zero()) {
            if let Some((ask, got)) = &watch {
                if let Some(hwnd) = asked {
                    if let Ok((hash, ogeler)) = got.try_recv() {
                        asked = None;
                        let hizli = matches!(ogeler, Some(Some((_, true))));
                        if let Some(ogeler) = ogeler {
                            liste = match (ogeler.map(|o| o.0), liste) {
                                (Some(k), Some((x, t, n))) if x == k => Some((k, t, n + 1)),
                                (Some(k), _) => Some((k, Instant::now(), 1)),
                                (None, _) => None,
                            };
                            // Ozet ayniysa `dolu` da aynidir.
                            let sure = |t: Instant| if hizli { t.elapsed() >= LIST_CALM } else { t.max(start + LIST_FROM_SLOW).elapsed() >= LIST_CALM_SLOW };
                            if liste.is_some_and(|(k, t, n)| n >= WAIT_SAMPLES && sure(t) && Some(k) != eski_liste) {
                                run.izlendi = run.last.then_some(true);
                                return Ok(Some(start.elapsed()));
                            }
                        }
                        let durgun = calm.add(hash.map(|h| (hwnd, h)));
                        let hizli = hizli && liste.is_some_and(|l| l.2 >= 2);
                        let bitti = if hizli { durgun || calm.still(Instant::now()) >= WAIT_CALM } else { durgun };
                        if bitti && start.elapsed() >= if hizli { WAIT_MIN } else { WAIT_MIN_SLOW } {
                            run.izlendi = run.last.then_some(false);
                            return Ok(Some(start.elapsed()));
                        }
                    }
                } else if Instant::now() >= next {
                    next = Instant::now() + WAIT_STEP;
                    match self.pick(&pick) {
                        Ok(t) => {
                            let hwnd = if let Target::Window(w) = &t { w.hwnd } else { 0 };
                            let ogeler = eski_liste.is_some() && start.elapsed() >= LIST_FROM;
                            asked = ask.send((t, ogeler)).is_ok().then_some(hwnd);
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
        // Hic ornek alinamadiysa oynadigi soylenemez; o zaman olagan durulma beklenir.
        if run.last && watch.is_some() && calm.last.is_some() {
            run.izlendi = Some(calm.count < 2);
        }
        Ok(None)
    }

    /// Ozeti ayri parcacikta alir: donmus pencerenin yakalanmasi durdurmayi ve sureyi geciktirmez.
    /// Parcacik acilmaz ya da cokerse kanal kapanir, bekleme sureye doner.
    /// `true` istenirse ogelerin ozeti de alinir; `eski` modelin gordugu ekrandir.
    #[allow(clippy::type_complexity)]
    fn watcher(&self, eski: Option<Arc<Snapshot>>) -> (Sender<(Target, bool)>, Receiver<(Option<u64>, Option<Bakis>)>) {
        let (ask, targets) = channel::<(Target, bool)>();
        let (give, got) = channel();
        let (screen, elements) = (self.parts.screen.clone(), self.parts.elements.clone());
        let _ = std::thread::Builder::new().name("bekle-ekran".into()).spawn(move || {
            for (t, ogeler) in targets {
                let hash = screen.capture_hash(&t).ok().flatten().map(|(_, h)| h);
                let ogeler = ogeler.then(|| match &t {
                    Target::Window(w) => elements.list(w, ELEMENT_LIMIT, LIST_BUDGET).ok().and_then(|l| {
                        signature(&l).map(|k| (k, eski.as_deref().is_some_and(|e| dolu(&e.elements, &l))))
                    }),
                    _ => None,
                });
                if give.send((hash, ogeler)).is_err() {
                    return;
                }
            }
        });
        (ask, got)
    }

    fn point(&self, a: &Action, p: &Ready, hold: bool) -> Option<(Shown<'_>, Duration)> {
        let f = self.pointer.as_ref()?;
        let spot = |(x, y): (i32, i32)| Rect { x, y, w: 1, h: 1 };
        let rect = match (&p.live, &p.focused, p.points.first(), &p.window) {
            (Some(e), ..) => Some(e.rect),
            (_, Some(e), ..) if !container(e) => Some(e.rect),
            (.., Some(&at), _) => Some(spot(at)),
            (.., Some(w)) if matches!(a, Action::FocusWindow { .. }) => Some(w.rect),
            (.., Some(w)) => Some(spot(w.rect.center())),
            _ => None,
        };
        let (verb, name) = cue(a, p);
        let way = f(Some(Cue {
            rect: rect.filter(|r| !r.is_empty()),
            verb: &verb,
            name,
            window: p.window.as_ref(),
            click: matches!(a, Action::ClickElement { .. } | Action::ClickPoint { .. }),
            hold,
        }));
        hold.then(|| (Shown(f), way.min(GLIDE_MAX)))
    }

    /// Hicbir sey gonderilmeden bayatlayan hedef kesin ayni kaldiysa bakisi tazeler (`true`): ayni
    /// ogenin yeni hali ya da tasinan pencerenin yeni yeri. Emin olunamayan her neden `false`.
    fn renew(&self, run: &mut Run, a: &Action, e: &Error) -> Result<bool> {
        let Error::Stale(why) = e else { return Ok(false) };
        let Some(snap) = run.snap.clone() else { return Ok(false) };
        let Some(old) = &snap.window else { return Ok(false) };
        // Partide girdi gittiyse koordinatin gosterdigi yer degismis olabilir.
        let by_number = matches!(a, Action::ClickElement { .. } | Action::SetText { .. });
        if !by_number && run.sent {
            return Ok(false);
        }
        let mut new = Snapshot::clone(&snap);
        match reason(why) {
            Reason::WindowMoved => new.window = Some(self.live_window(old)?),
            Reason::NotFront => {
                if !self.raise(run, &snap, old)? {
                    return Ok(false);
                }
                new.window = Some(self.live_window(old)?);
                new.front = Some(old.hwnd);
            }
            Reason::ElementGone => {
                let end = Instant::now() + RENEW_WAIT;
                while Instant::now() < end {
                    std::thread::sleep(TICK);
                    self.guard(run)?;
                }
                let w = self.live_window(old)?;
                let Ok(list) = self.list(&w) else {
                    self.guard(run)?;
                    return Ok(false);
                };
                let mut found = false;
                for e in new.elements.iter_mut().filter(|e| wanted(a, e) && !e.runtime_id.is_empty()) {
                    let mut same = list.iter().filter(|n| n.hwnd == e.hwnd && key(n) == key(e));
                    if let (Some(n), None) = (same.next(), same.next()) {
                        *e = Element { no: e.no, ..n.clone() };
                        found = true;
                    }
                }
                if !found {
                    return Ok(false);
                }
            }
            _ => return Ok(false),
        }
        self.guard(run)?;
        run.snap = Some(Arc::new(new));
        run.strict = true;
        Ok(true)
    }

    /// Tum aday ogeler, gercekten vurulan pencereler ve metnin icindeki tuslar icin en agir karar.
    /// Ikinci deger: onay isteyen hedeflerin hepsi siradan mi? Degilse yalniz siradan olmayan nedenler soylenir.
    fn risk_of(&self, a: &Action, p: &Ready) -> (Risk, bool) {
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
        let mut nedenler: Vec<(bool, String)> = vec![];
        let mut weigh = |a: &Action, window, element, focused| {
            let ctx = RiskContext { mode: self.mode(), window, element, focused };
            match (self.parts.risk)(a, &ctx) {
                Risk::Allow => None,
                Risk::Confirm(why) => {
                    let n = (self.siradan.as_ref().is_some_and(|f| f(a, &ctx, &why)), why);
                    if !nedenler.contains(&n) {
                        nedenler.push(n);
                    }
                    None
                }
                r => Some(r),
            }
        };
        for (window, element) in all {
            if let Some(r) = weigh(a, window, element, p.focused.as_ref()) {
                return (r, false);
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
                if !used {
                    continue;
                }
                if let Some(r) = weigh(&Action::Key { combo: combo.into() }, w, None, focused) {
                    return (r, false);
                }
            }
        }
        if let Some(n) = self.veri_cikisi(a) {
            nedenler.push((false, n));
        }
        if nedenler.is_empty() {
            return (Risk::Allow, false);
        }
        let siradan = nedenler.iter().all(|(s, _)| *s);
        let soylenen: Vec<String> = nedenler.into_iter().filter(|(s, _)| *s == siradan).map(|(_, n)| n).collect();
        (Risk::Confirm(soylenen.join("; ")), siradan)
    }

    /// `yine`: guvenlik kapisinin nedenine frenin ekledigi neden.
    fn confirmed(&self, run: &mut Run, a: &Action, p: Ready, (why, siradan): (&str, bool), yine: Option<&str>, pointer: bool) -> Result<Ready> {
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
        let detail = format!("{}.\nNeden soruluyor: {}", describe(a, &p), kisa_neden(why));
        // Soru acikken girdi gondermiyoruz: nobet kapali, onaylayan fare duraklatma sayilmaz.
        // Cevaptan sonra her dokunus duraklatir; taban yenilenmedigi icin duraklama onayi yener.
        (self.parts.active)(false);
        self.guard(run)?;
        let req = ConfirmRequest { title: "Onay gerekiyor".into(), detail, needs_click: true, siradan };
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
        match yine_sor(self.risk_of(a, &now), yine) {
            (Risk::Block(s), _) => Err(Error::Blocked(s)),
            (Risk::Confirm(s), simdi) if s != why || (siradan && !simdi) => Err(Error::Stale("onay nedeni degisti; onay gecersiz".into())),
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
        // "Hayır" denen soru ayni gorevde hemen yeniden sorulmaz; model israr etse de cevap aynidir.
        // Gorevi bildirmeyen (0) dis istemcide yeni istek ayirt edilemez, orada hep sorulur.
        let gorev = lock(&self.fren).gorev();
        let soru = format!("{}\n{}", req.title, req.detail);
        if lock(&self.ret).as_ref().is_some_and(|(g, s, t)| gorev != 0 && *g == gorev && *s == soru && t.elapsed() < RET_SURESI) {
            return Err(Error::Denied);
        }
        let child = StopToken::new();
        let done = AtomicBool::new(false);
        let turn = self.mode_turn();
        let basla = Instant::now();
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
            false => {
                // Suresi dolan soru "hayir" degildir.
                if basla.elapsed() < self.cfg.confirm_timeout {
                    *lock(&self.ret) = Some((gorev, soru, Instant::now()));
                }
                Err(Error::Denied)
            }
        }
    }

    fn is_front(&self, w: &WindowInfo) -> Result<bool> {
        Ok(self.parts.desktop.foreground()?.is_some_and(|f| f.hwnd == w.hwnd && same_owner(&f, w)))
    }

    /// Hedef bakis aninda da arkadaydi ve ondeki pencere o zamandan beri degismedi (or. istek Ajan'in
    /// cubugundan yazildi): kullanici araya girmemistir, pencere one getirilir. Ayni uygulamanin iletisi
    /// ondeyse, bakistan sonra baska pencereye gecildiyse ya da girdi gittiyse dokunulmaz.
    fn raise(&self, run: &Run, snap: &Snapshot, old: &WindowInfo) -> Result<bool> {
        if self.mode() != Mode::Drive || run.sent || self.cfg.only_app.is_some() || snap.front == Some(old.hwnd) {
            return Ok(false);
        }
        let front = self.parts.desktop.foreground()?;
        if front.as_ref().map(|f| f.hwnd) != snap.front || front.is_some_and(|f| f.pid == old.pid || f.elevated) {
            return Ok(false);
        }
        let w = self.live_anywhere(old)?;
        self.guard(run)?;
        if self.parts.desktop.focus(&w).is_err() {
            self.guard(run)?;
            return Ok(false);
        }
        let end = Instant::now() + FRONT_WAIT;
        while !self.is_front(&w)? {
            if Instant::now() > end {
                return Ok(false);
            }
            std::thread::sleep(TICK);
            self.guard(run)?;
        }
        Ok(true)
    }

    /// Pencere hala ayni surec mi, izinli mi, yonetici degil mi, (suruste) onde mi.
    fn live_window(&self, old: &WindowInfo) -> Result<WindowInfo> {
        let w = self.live_anywhere(old)?;
        if self.mode() == Mode::Drive && !self.is_front(&w)? {
            return Err(Error::Stale("pencere onde degil; pencere_sec kullan".into()));
        }
        Ok(w)
    }

    fn live_anywhere(&self, old: &WindowInfo) -> Result<WindowInfo> {
        let w = self.parts.desktop.refresh(old).map_err(stale)?;
        if w.hwnd != old.hwnd || !same_owner(&w, old) {
            return Err(Error::Stale("pencere baska bir surece ait".into()));
        }
        if !self.allowed(&w) {
            return Err(Error::Blocked("bu pencere izinli degil".into()));
        }
        not_elevated(&w)?;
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
                known(run.sent || run.strict, r.live.as_ref())?;
                r.points.push((*x, *y));
            }
            Action::Drag { from, to } => {
                no_background()?;
                still()?;
                for (x, y) in [*from, *to] {
                    let e = self.seen_at(snap, x, y)?;
                    known(run.sent || run.strict, e.as_ref())?;
                    r.seen.extend(e);
                }
                r.points.extend([*from, *to]);
            }
            Action::Scroll { at, .. } => {
                no_background()?;
                if at.is_some() || run.older {
                    still()?;
                }
                if let (Some((x, y)), true) = (at, run.strict) {
                    let e = self.seen_at(snap, *x, *y)?;
                    known(true, e.as_ref())?;
                    r.seen.extend(e);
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
                    let same = r.focused.as_ref().map(key) == focus_of(snap).map(key) && w.title == seen.title;
                    if run.older && !run.sent && !same {
                        return Err(Error::Stale(format!("{} gecerli son ekran degil", snap.id)));
                    }
                    // Model dusunurken kullanici baska bir alana gectiyse onun yazdigi yere yazilmaz.
                    // Ayni yerde yeniden cizilen kutu ayni kutudur.
                    let baska = |(f, g): (&Element, &Element)| {
                        editable(f) && editable(g) && f.runtime_id != g.runtime_id && (&f.name, f.rect) != (&g.name, g.rect)
                    };
                    if matches!(a, Action::Type { .. }) && !run.sent && r.focused.as_ref().zip(focus_of(snap)).is_some_and(baska) {
                        return Err(Error::Stale("odak baska bir ogede".into()));
                    }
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
        if drive && (run.sent || run.strict) {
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
        let run = Run {
            snap: None,
            base: self.parts.stop.epoch(),
            cancel,
            sent: false,
            last: false,
            izlendi: None,
            note: None,
            older: false,
            strict: false,
            renewed: false,
            fren: None,
            kesildi: false,
        };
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
        lock(&self.state).forget();
        /// Parolanin kopyasi hangi yoldan cikilirsa cikilsin silinir.
        struct Silinen(Vec<char>);
        impl Drop for Silinen {
            fn drop(&mut self) {
                for c in &mut self.0 {
                    unsafe { std::ptr::write_volatile(c, '\0') };
                }
                std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
            }
        }
        // Yer bastan ayrilir: buyurken eski kopya bellekte kalmasin.
        let mut chars = Silinen(Vec::with_capacity(secret.len()));
        chars.0.extend(secret.chars());
        for parca in chars.0.chunks(4) {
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

const RET_SURESI: Duration = Duration::from_secs(60);

/// Kartta gorunen neden: "onay gerektirir" zaten sorunun kendisidir.
pub(crate) fn kisa_neden(n: &str) -> String {
    escape(&n.replace(", onay gerektirir", "").replace(" onay gerektirir", ""), 1000)
}

/// Basilan ogenin kendisi.
fn hedef(p: &Ready) -> Option<&Element> {
    p.live.as_ref().or(p.hits.first().map(|h| &h.el))
}

/// Ikinci gonderim otomatik izinle gecmez: her zaman gercekten sorulur.
fn yine_sor((risk, siradan): (Risk, bool), yine: Option<&str>) -> (Risk, bool) {
    match (risk, yine) {
        (Risk::Confirm(s), Some(y)) => (Risk::Confirm(format!("{y}; {s}")), false),
        (r, _) => (r, siradan),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tus_etiketi() {
        assert_eq!(key_label("enter"), "Enter");
        assert_eq!(key_label("ctrl + shift+s"), "Ctrl+Shift+S");
        for tek in ["a", "7", "ş", "+", "", "shift+a"] {
            assert_eq!(key_label(tek), "Tuşa basıyor", "{tek}");
        }
    }

    #[test]
    fn parola_alaninin_adi_gosterilmez() {
        let el = |password| Element {
            no: 1,
            role: "field".into(),
            name: "Ad".into(),
            value: None,
            rect: Rect::default(),
            enabled: true,
            focused: false,
            password,
            hwnd: 1,
            runtime_id: vec![1],
            acts: vec![],
        };
        let click = Action::ClickElement { no: 1, button: Button::Left, count: 1 };
        for (password, name) in [(false, Some("Ad")), (true, None)] {
            let p = Ready { live: Some(el(password)), ..Default::default() };
            assert_eq!(cue(&click, &p).1, name);
        }
    }
}
