//! Komut cubugu. Yazi alani gercek EDIT denetimidir: IME, pano, geri alma ve Turkce harfler Windows'tan gelir.
use crate::cizim::*;
use crate::gecmis::History;
use crate::metin::{visible, wide};
use crate::onay::{real_click, recent};
use crate::pencere::*;
use crate::tepsi::{self, Item};
use crate::yerlesim::*;
use crate::{Status, UiEvent};
use ortak::{Mode, Rect, Result};
use std::cell::{Cell, RefCell};
use std::sync::mpsc;
use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_3;
use windows::core::{w, Interface, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use wry::WebViewExtWindows;

pub(crate) const CLASS: PCWSTR = w!("Ajan.Arayuz.Cubuk");
const MAX_TEXT: usize = 8000;
/// Mikrofon dugmesi bundan uzun basilirsa basili tutma, kisaysa tek tik sayilir.
const BASILI_SAYILIR: std::time::Duration = std::time::Duration::from_millis(350);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Button {
    Mode,
    Clear,
    Chat,
    Mic,
    /// Durdurulmusken "Devam et" olur.
    Stop,
}

struct HwndHandle(HWND);
impl raw_window_handle::HasWindowHandle for HwndHandle {
    fn window_handle(
        &self,
    ) -> std::result::Result<raw_window_handle::WindowHandle<'_>, raw_window_handle::HandleError> {
        let raw = std::num::NonZeroIsize::new(self.0 .0 as isize)
            .ok_or(raw_window_handle::HandleError::Unavailable)?;
        let h = raw_window_handle::Win32WindowHandle::new(raw);
        Ok(unsafe {
            raw_window_handle::WindowHandle::borrow_raw(raw_window_handle::RawWindowHandle::Win32(h))
        })
    }
}

struct WebHost {
    _ctx: wry::WebContext,
    view: wry::WebView,
    rx: mpsc::Receiver<String>,
    width_dp: Cell<i32>,
    height_dp: Cell<i32>,
    suspended: Cell<bool>,
}

const WEB_W_MINI_DP: i32 = 248;
const WEB_H_MINI_DP: i32 = 44;
const WEB_W_DP: i32 = 540;
const WEB_H_DP: i32 = 410;
/// Sayfa uyurken biriken ileti siniri.
const BIRIKEN: usize = 60;

pub(crate) struct Bar {
    pub hwnd: HWND,
    pub visible: Cell<bool>,
    pub excluded: bool,
    edit: HWND,
    font: Cell<HFONT>,
    brush: Cell<HBRUSH>,
    dpi: Cell<u32>,
    layout: Cell<BarLayout>,
    history: RefCell<History>,
    hover: Cell<Option<Button>>,
    /// Basilan dugme; fiziksel tik ise sirasi.
    pressed: Cell<Option<(Button, Option<u64>)>>,
    /// Mikrofon dugmesine basilma ani (basili tutup konusma ayrimi icin).
    mic_down: Cell<Option<std::time::Instant>>,
    /// Sayfadaki mikrofon dugmesi bu andan beri basili.
    mic_web: Cell<Option<std::time::Instant>>,
    pointer: Pointer,
    was_empty: Cell<bool>,
    prev: Cell<Option<HWND>>,
    place: Cell<Option<(i32, i32)>>,
    web: RefCell<Option<WebHost>>,
    /// Sayfa uyurken gelen iletiler; uyaninca yazilir.
    birikmis: RefCell<Vec<(String, bool)>>,
    /// Gorunurken sohbetten is istendi.
    pub istendi: Cell<bool>,
    ambient_tick: Cell<u32>,
    last_ambient: Cell<(u8, u8, u8, u8)>,
    /// Sayfaya son bildirilen konusma duzeyi.
    konusma: Cell<Option<f32>>,
}

pub(crate) fn status_color(s: Status) -> Color {
    match s {
        Status::Ready => 0x4C8DFF,
        Status::Working => 0x2FB574,
        Status::Paused => 0xF0A92E,
        Status::Stopped => 0xE5484D,
        Status::Listening => 0x9B7BFF,
    }
}
pub(crate) fn mode_label(m: Mode) -> &'static str {
    match m {
        Mode::DryRun => "Deneme",
        Mode::Guide => "Göster",
        Mode::Background => "Arka",
        Mode::Drive => "Yap",
    }
}

fn mode_color(m: Mode, t: &Theme) -> Color {
    match m {
        Mode::Drive => t.ok,
        Mode::Guide => t.accent,
        Mode::Background => t.warn,
        Mode::DryRun => t.dim,
    }
}

/// Cubugun cizimi; pencereden bagimsiz.
pub(crate) struct Look<'a> {
    pub status: Status,
    pub mode: Mode,
    pub chat_mode: bool,
    pub note: &'a str,
    pub hover: Option<Button>,
    pub dpi: u32,
}
pub(crate) fn draw(g: &Gfx, p: &Pen, t: &Theme, l: &BarLayout, k: &Look) {
    // Temiz yuzey: ustte ince komut satiri, altta okunakli yazili cevap bolumu.
    p.fill(Rect { x: 0, y: 0, w: l.w, h: l.h }, 0.0, t.bg, 1.0);
    let sep_y = px(52, k.dpi);
    p.fill(Rect { x: 0, y: sep_y, w: l.w, h: l.h - sep_y }, 0.0, t.fill, 1.0);
    p.fill(Rect { x: 0, y: sep_y, w: l.w, h: 1 }, 0.0, t.line, 1.0);

    let (cx, cy) = (l.dot.x as f32 + l.dot.w as f32 / 2.0, l.dot.y as f32 + l.dot.h as f32 / 2.0);
    p.dot((cx, cy), l.dot.w as f32 * 1.15, status_color(k.status), 0.22);
    p.dot((cx, cy), l.dot.w as f32 / 2.0, status_color(k.status), 1.0);

    // Etkilesimli mod hapi (Goster <-> Yap)
    let mc = mode_color(k.mode, t);
    let m_alpha = if k.hover == Some(Button::Mode) { 0.28 } else { 0.14 };
    p.fill(l.mode_btn, pxf(13.0, k.dpi), mc, m_alpha);
    if let Ok(text) = g.text(mode_label(k.mode), bold(11.5), k.dpi, l.mode_btn.w as f32, true) {
        p.text_center(&text, l.mode_btn, mc);
    }

    let stopped = k.status == Status::Stopped;
    let button = |r: Rect, which: Button, glyph: &str, c: Color, on: Option<Color>| {
        let back = on.or((k.hover == Some(which)).then_some(t.hover));
        if let Some(b) = back {
            p.fill(r, pxf(10.0, k.dpi), b, 1.0);
        }
        if let Ok(text) = g.text(glyph, icon(14.0), k.dpi, r.w as f32, true) {
            p.text_center(&text, r, c);
        }
    };
    let chat = if k.chat_mode { (0xFFFFFF, Some(0x8B5CF6)) } else { (t.dim, None) };
    button(l.chat, Button::Chat, "\u{E8F2}", chat.0, chat.1);
    let listening = k.status == Status::Listening;
    let mic = if listening { (0xFFFFFF, Some(status_color(k.status))) } else { (t.dim, None) };
    button(l.mic, Button::Mic, "\u{E720}", mic.0, mic.1);
    button(l.stop, Button::Stop, "", t.stop, None);
    let (cx, cy) = l.stop.center();
    let half = px(5, k.dpi);
    if stopped {
        let (x, y, h) = (cx as f32, cy as f32, half as f32);
        p.poly(&[(x - h * 0.7, y - h), (x + h, y), (x - h * 0.7, y + h)], t.ok, None);
    } else {
        let stop_col = if k.status == Status::Working || k.hover == Some(Button::Stop) { t.stop } else { t.dim };
        p.fill(Rect { x: cx - half, y: cy - half, w: 2 * half, h: 2 * half }, pxf(2.5, k.dpi), stop_col, 1.0);
    }

    // Alt cevap alani: okunakli, 2 satira kadar sarilan temiz yazi + sagda kucuk X temizleme dugmesi.
    let clear_back = (k.hover == Some(Button::Clear)).then_some(t.hover);
    if let Some(b) = clear_back {
        p.fill(l.clear, pxf(6.0, k.dpi), b, 1.0);
    }
    if let Ok(x_ic) = g.text("\u{E8BB}", icon(10.5), k.dpi, l.clear.w as f32, true) {
        p.text_center(&x_ic, l.clear, t.dim);
    }

    let (line, col) = match k.hover {
        Some(Button::Mode) => ("Modu değiştir: Göster (ekranda işaretle) ↔ Yap (uygula)".to_owned(), t.dim),
        Some(Button::Clear) => ("Yazıyı ve ekrandaki çizimleri temizle".to_owned(), t.dim),
        Some(Button::Chat) if k.chat_mode => ("Sürekli dinleme açık (iş sürerken de “dur” diyebilirsin) — kapatmak için tıkla".to_owned(), t.dim),
        Some(Button::Chat) => ("Sürekli dinleme (eller serbest sohbet)".to_owned(), t.dim),
        Some(Button::Mic) if listening && k.chat_mode => ("Bu sözü atla (sürekli dinleme açık kalır)".to_owned(), t.dim),
        Some(Button::Mic) if listening => ("Dinlemeyi bitir ve yazıya çevir".to_owned(), t.dim),
        Some(Button::Mic) => ("Konuş (tıkla ya da basılı tut)".to_owned(), t.dim),
        Some(Button::Stop) if stopped => ("Devam et".to_owned(), t.dim),
        Some(Button::Stop) => ("Durdur (veya iki kez Esc)".to_owned(), t.dim),
        None if k.note.is_empty() => (format!("{} · {} — yaz ya da mikrofona bas", k.status.label(), mode_label(k.mode)), t.dim),
        None => (k.note.to_owned(), t.text),
    };
    p.clip(l.status, || {
        if let Ok(text) = g.text(&line, font(13.0), k.dpi, l.status.w as f32, false) {
            p.text(&text, l.status.x as f32, l.status.y as f32, col);
        }
    });
}

/// Sayfada yalniz kendi betigimiz calisir: her acilista yeni nonce, CSP'ye ve betik etiketine yazilir.
fn sayfa() -> String {
    use std::hash::{BuildHasher, RandomState};
    let nonce = format!("{:016x}{:016x}", RandomState::new().hash_one(1), RandomState::new().hash_one(2));
    include_str!("sayfa.html").replace("AJAN_NONCE", &nonce)
}

pub(crate) fn birakma_olayi(basili: std::time::Duration) -> UiEvent {
    if basili >= BASILI_SAYILIR { UiEvent::MicHoldEnd } else { UiEvent::MicTap }
}

/// Kapatma ve durum disindaki her `/canli` komutu ve modu anan her soz acma sayilir; fazlasi yalniz gercek tus ister.
fn canli_acar(komut: &str) -> bool {
    let k: String = komut.chars().map(|c| match c { 'ı' | 'İ' | 'I' => 'i', 'ö' | 'Ö' => 'o', 'ğ' | 'Ğ' => 'g', c => c.to_ascii_lowercase() }).collect();
    let k = k.split_whitespace().collect::<Vec<_>>().join(" ");
    // `canli::komut` bastaki "ajan" sozcugunu atar.
    let k = k.strip_prefix("ajan").map_or(k.as_str(), |k| k.trim_start_matches([',', ' ']));
    let anar = k.contains("canli kontrol") || k.contains("canli mod") || k.contains("ogretmen mod");
    if !k.trim_start().starts_with('/') && anar && !k.contains("kapat") {
        return true;
    }
    let mut s = k.split_whitespace();
    s.next().is_some_and(|k| k.trim_end_matches(['.', '!', '?']) == "/canli") && !matches!(s.next(), Some("kapat" | "durum"))
}

/// Imlecten onceki sozcugun basi (Ctrl+Geri).
fn word_start(s: &[u16], at: usize) -> usize {
    let space = |i: usize| s[i] == 0x20;
    let mut i = at.min(s.len());
    while i > 0 && space(i - 1) {
        i -= 1;
    }
    while i > 0 && !space(i - 1) {
        i -= 1;
    }
    i
}
/// Cok satirli pano metni tek satira iner; gizli karakterler gorunur olur.
fn pasted(s: &str) -> String {
    let flat = s.split(['\r', '\n', '\t']).map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ");
    visible(&flat)
}

impl Bar {
    pub(crate) fn new(app: &App) -> Result<Self> {
        let l = bar_layout(96, line_height(96));
        let size = Rect { x: -20_000, y: -20_000, w: l.w, h: l.h };
        let style = WS_POPUP | WS_CLIPCHILDREN;
        let hwnd = create(CLASS, WS_EX_TOPMOST | WS_EX_TOOLWINDOW, style, size, HWND::default())?;
        let es = WINDOW_STYLE(ES_AUTOHSCROLL as u32);
        let edit = create(w!("EDIT"), WINDOW_EX_STYLE(0), WS_CHILD | WS_VISIBLE | es, l.edit, hwnd)?;
        let place = app.cfg.place_file.as_ref().and_then(|f| std::fs::read_to_string(f).ok());
        unsafe {
            SendMessageW(edit, EM_LIMITTEXT, WPARAM(MAX_TEXT), LPARAM(0));
            let _ = SetWindowTextW(edit, w!(""));
            // Eski yordam pencerede durur: `Bar` henuz yokken gelen iletiler de ona gider.
            SetWindowLongPtrW(edit, GWLP_USERDATA, GetWindowLongPtrW(edit, GWLP_WNDPROC));
            SetWindowLongPtrW(edit, GWLP_WNDPROC, edit_proc as *const () as isize);
        }
        let bar = Self {
            hwnd,
            visible: Cell::new(false),
            excluded: exclude(hwnd),
            edit,
            font: Cell::default(),
            brush: Cell::default(),
            dpi: Cell::new(0),
            layout: Cell::new(l),
            history: RefCell::default(),
            hover: Cell::new(None),
            pressed: Cell::new(None),
            mic_down: Cell::new(None),
            mic_web: Cell::new(None),
            pointer: Pointer::default(),
            was_empty: Cell::new(true),
            prev: Cell::new(None),
            place: Cell::new(place.as_deref().and_then(parse_place)),
            web: RefCell::new(None),
            birikmis: RefCell::default(),
            istendi: Cell::new(false),
            ambient_tick: Cell::new(0),
            last_ambient: Cell::new((0, 0, 0, 0)),
            konusma: Cell::new(None),
        };
        let init_dpi = screens().first().map_or(96, |s| s.dpi);
        if !app.cfg.offscreen {
            bar.init_web(app, init_dpi);
        }
        bar.set_dpi(app, init_dpi);
        bar.restyle(app);
        Ok(bar)
    }

    fn init_web(&self, app: &App, dpi: u32) {
        let data_dir = std::env::var_os("LOCALAPPDATA")
            .map(|d| std::path::PathBuf::from(d).join("Ajan").join("webview2"));
        let mut ctx = wry::WebContext::new(data_dir);
        let (tx, rx) = mpsc::channel::<String>();
        let hub_raw = app.hub.get().0 as isize;
        let (en, boy) = if app.ada.get() { (WEB_W_DP, WEB_H_DP) } else { (WEB_W_MINI_DP, WEB_H_MINI_DP) };
        let w = px(en, dpi).max(1) as u32;
        let h = px(boy, dpi).max(1) as u32;
        let dark = app.tema().dark;
        glass_window(self.hwnd, dark);
        let built = wry::WebViewBuilder::with_web_context(&mut ctx)
            .with_html(sayfa())
            .with_transparent(true)
            .with_background_color((0, 0, 0, 0))
            .with_bounds(wry::Rect {
                position: wry::dpi::PhysicalPosition::new(0, 0).into(),
                size: wry::dpi::PhysicalSize::new(w, h).into(),
            })
            .with_ipc_handler(move |req| {
                let _ = tx.send(req.body().to_string());
                unsafe {
                    let _ = PostMessageW(HWND(hub_raw as _), WEB_IPC, WPARAM(0), LPARAM(0));
                }
            })
            .build_as_child(&HwndHandle(self.hwnd));
        if let Ok(view) = built {
            unsafe {
                let _ = ShowWindow(self.edit, SW_HIDE);
            }
            *self.web.borrow_mut() = Some(WebHost {
                _ctx: ctx,
                view,
                rx,
                width_dp: Cell::new(en),
                height_dp: Cell::new(boy),
                suspended: Cell::new(false),
            });
        }
    }

    /// Gizliyken WebView2 islemcisini dusuk bellek moduna alip askiya alir.
    fn suspend_web(&self) {
        let Some(ref web) = *self.web.borrow() else { return };
        if web.suspended.replace(true) {
            return;
        }
        let _ = web.view.set_visible(false);
        let _ = web.view.set_memory_usage_level(wry::MemoryUsageLevel::Low);
        if let Some(wv3) = unsafe { web.view.controller().CoreWebView2() }
            .ok()
            .and_then(|c| c.cast::<ICoreWebView2_3>().ok())
        {
            let handler = webview2_com::TrySuspendCompletedHandler::create(Box::new(|_hr, _ok| Ok(())));
            unsafe {
                let _ = wv3.TrySuspend(&handler);
            }
        }
    }

    /// Hic gosterilmemis sayfayi da uyutur.
    pub(crate) fn uyut(&self) {
        self.suspend_web();
    }

    /// Gosterilmeden once askidaki WebView2'yi uyandirip normal bellek moduna dondurur.
    fn resume_web(&self) {
        let Some(ref web) = *self.web.borrow() else { return };
        if !web.suspended.replace(false) {
            return;
        }
        if let Some(wv3) = unsafe { web.view.controller().CoreWebView2() }
            .ok()
            .and_then(|c| c.cast::<ICoreWebView2_3>().ok())
        {
            unsafe {
                let _ = wv3.Resume();
            }
        }
        let _ = web.view.set_memory_usage_level(wry::MemoryUsageLevel::Normal);
        let _ = web.view.set_visible(true);
    }

    fn web_dims(&self, dpi: u32) -> Option<(i32, i32)> {
        self.web
            .borrow()
            .as_ref()
            .map(|w| (px(w.width_dp.get(), dpi), px(w.height_dp.get(), dpi)))
    }

    fn resize_web(&self, app: &App, width_dp: i32, height_dp: i32) {
        let cw = width_dp.clamp(WEB_W_MINI_DP, 640);
        let ch = height_dp.clamp(WEB_H_MINI_DP, 480);
        let dpi = self.dpi.get().max(96);
        let (w, h) = (px(cw, dpi), px(ch, dpi));
        let cur = self.rect();
        // Alt-orta noktayi sabit tut: mini hap tiklaninca ortadan iki yana ve yukari yumusakca acilir.
        let mut new_x = cur.x + (cur.w - w) / 2;
        let mut new_y = cur.y + cur.h - h;
        // Ada: ust-orta sabit, asagi acilir.
        if app.ada.get() {
            new_y = cur.y;
        }
        let all = screens();
        if let Some(s) = screen_at(&all, cur.x + cur.w / 2, cur.y + cur.h / 2) {
            (new_x, new_y) = clamp_into(new_x, new_y, w, h, s.work);
        }
        if let Some(ref web) = *self.web.borrow() {
            web.width_dp.set(cw);
            web.height_dp.set(ch);
            let _ = web.view.set_bounds(wry::Rect {
                position: wry::dpi::PhysicalPosition::new(0, 0).into(),
                size: wry::dpi::PhysicalSize::new(w as u32, h as u32).into(),
            });
        }
        unsafe {
            let _ = SetWindowPos(self.hwnd, None, new_x, new_y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
        }
        glass_window(self.hwnd, app.tema().dark);
    }

    pub(crate) fn sync_web(&self, app: &App) {
        let Some(ref web) = *self.web.borrow() else { return };
        if web.suspended.get() {
            return;
        }
        let status = match app.view() {
            Status::Ready => "ready",
            Status::Working => "working",
            Status::Paused => "paused",
            Status::Stopped => "stopped",
            Status::Listening => "listening",
        };
        let mode = match app.mode.get() {
            Mode::DryRun => "dry",
            Mode::Guide => "guide",
            Mode::Background => "bg",
            Mode::Drive => "drive",
        };
        let active_app = self
            .prev
            .get()
            .and_then(window_title_short)
            .unwrap_or_default();
        let program = self.prev.get().and_then(program_adi).unwrap_or_default();
        let chips: serde_json::Value = serde_json::from_str(&crate::cipler::cipler_json(cip_adi(&program, &active_app)))
            .unwrap_or_else(|_| serde_json::json!([]));
        let payload = serde_json::json!({
            "status": status,
            "mode": mode,
            "chat_mode": app.chat_mode.get(),
            "canli_kip": app.canli.get(),
            "dinleme": app.dinleme.get().is_some(),
            "dark": app.tema().dark,
            "ada": app.ada.get(),
            "ada_cam": app.ada_cam.get(),
            "yuz": app.yuz.get(),
            "active_app": active_app,
            "chips": chips,
        });
        let _ = web.view.evaluate_script(&format!("window.ajanState && window.ajanState({payload});"));
    }

    /// Cubugun hemen arkasindaki/cevresindeki masaustu rengini ornekler ve cam rengini canli uyarlar.
    pub(crate) fn update_ambient(&self, force: bool) {
        if !self.visible.get() {
            return;
        }
        let n = self.ambient_tick.get().wrapping_add(1);
        self.ambient_tick.set(n);
        if !force && n % 12 != 0 {
            return;
        }
        let Some(ref web) = *self.web.borrow() else { return };
        let r = self.rect();
        let Some((cr, cg, cb, luma)) = sample_behind_rect(r) else { return };
        let prev = self.last_ambient.get();
        let diff = cr.abs_diff(prev.0) as u16
            + cg.abs_diff(prev.1) as u16
            + cb.abs_diff(prev.2) as u16
            + luma.abs_diff(prev.3) as u16;
        if !force && diff < 14 {
            return;
        }
        self.last_ambient.set((cr, cg, cb, luma));
        let _ = web.view.evaluate_script(&format!(
            "window.ajanAmbient && window.ajanAmbient({{r:{cr},g:{cg},b:{cb},luma:{luma}}});"
        ));
    }

    fn send_history_to_web(&self) {
        let Some(ref web) = *self.web.borrow() else { return };
        let path = std::env::var_os("LOCALAPPDATA")
            .map(|d| std::path::PathBuf::from(d).join("Ajan").join("gecmis.jsonl"));
        let items: Vec<serde_json::Value> = path
            .and_then(|p| std::fs::read_to_string(p).ok())
            .map(|s| s.lines().rev().filter_map(|l| serde_json::from_str(l).ok()).take(20).collect())
            .unwrap_or_default();
        let val = serde_json::Value::Array(items);
        let _ = web.view.evaluate_script(&format!("window.ajanHistory && window.ajanHistory({val});"));
    }

    fn send_clipboard_to_web(&self) {
        let Some(ref web) = *self.web.borrow() else { return };
        let text = read_clipboard_text().unwrap_or_default();
        if let Ok(js) = serde_json::to_string(&text) {
            let _ = web.view.evaluate_script(&format!("window.ajanClipboard && window.ajanClipboard({js});"));
        }
    }

    pub(crate) fn web_komutu(&self, komut: &str) {
        let Some(ref web) = *self.web.borrow() else { return };
        let _ = web.view.evaluate_script(&format!("window.ajanKomut && window.ajanKomut({});", serde_json::json!(komut)));
    }

    pub(crate) fn push_web_say(&self, text: &str, is_final: bool) {
        let Some(ref web) = *self.web.borrow() else { return };
        if web.suspended.get() {
            // Gecici durum yazilari sonradan anlamsizdir.
            if !text.is_empty() && (is_final || !text.trim_end().ends_with('…')) {
                let mut b = self.birikmis.borrow_mut();
                if b.len() >= BIRIKEN {
                    b.remove(0);
                }
                b.push((text.to_owned(), is_final));
            }
            return;
        }
        let Ok(js_text) = serde_json::to_string(text) else { return };
        let _ = web.view.evaluate_script(&format!(
            "window.ajanSay && window.ajanSay({js_text}, {is_final}, {});",
            is_final && crate::surat::olumsuz(text)
        ));
    }

    fn settings_path() -> Option<std::path::PathBuf> {
        std::env::var_os("LOCALAPPDATA").map(|d| std::path::PathBuf::from(d).join("Ajan").join("ayarlar.json"))
    }

    fn send_settings_to_web(&self) {
        let Some(ref web) = *self.web.borrow() else { return };
        // Okunamayan dosya yerine varsayilanlar gosterilirse "Kaydet" secimleri onlarla ezerdi.
        let mut obj = match Self::settings_path().map_or_else(|| Ok(Default::default()), |p| crate::dosya::ayar_oku(&p)) {
            Ok(o) => o,
            Err(e) => {
                self.push_web_say(&format!("Ayarlar açılamadı: {e}."), true);
                return;
            }
        };
        obj.entry("saglayici").or_insert_with(|| serde_json::json!("claude"));
        obj.entry("claude_hizli").or_insert_with(|| serde_json::json!("claude-sonnet-5-6"));
        obj.entry("claude_guclu").or_insert_with(|| serde_json::json!("claude-opus-5-6"));
        obj.entry("claude_acik_tut").or_insert_with(|| serde_json::json!(true));
        obj.entry("sohbet_modu").or_insert_with(|| serde_json::json!(false));
        obj.entry("uyandirma").or_insert(serde_json::Value::Null);
        obj.entry("ollama_model").or_insert_with(|| serde_json::json!("qwen3:4b"));
        obj.entry("onaysiz_calis").or_insert_with(|| serde_json::json!(false));
        obj.entry("gorunum").or_insert_with(|| serde_json::json!("ada"));
        obj.entry("ada_hap").or_insert_with(|| serde_json::json!(false));
        obj.entry("cam_kenar").or_insert_with(|| serde_json::json!(true));
        obj.entry("yuz").or_insert_with(|| serde_json::json!(true));
        obj.entry("imlec_hizi").or_insert_with(|| serde_json::json!("normal"));
        obj.entry("konusurken_ac").or_insert_with(|| serde_json::json!(false));
        let val = serde_json::Value::Object(crate::dosya::sayfaya(obj));
        let _ = web.view.evaluate_script(&format!("window.ajanSettings && window.ajanSettings({val});"));
    }

    fn save_settings_from_web(&self, app: &App, patch: &serde_json::Map<String, serde_json::Value>) {
        let Some(path) = Self::settings_path() else { return };
        if crate::dosya::sormayi_kapatir(&path, patch) && !recent(app.physical.last(), std::time::Instant::now()) {
            self.push_web_say("Sormadan çalışmayı yalnız sen açabilirsin: Kaydet'e kendin bas.", true);
            return;
        }
        match crate::dosya::ayar_kaydet(&path, patch) {
            Ok(()) => {
                self.push_web_say("Ayarlar kaydedildi (sonraki komutta geçerli).", true);
                if let (Some(g), Some(h)) = (patch.get("gorunum").and_then(|g| g.as_str()), patch.get("ada_hap").and_then(|h| h.as_bool())) {
                    app.gorunum(g, h);
                }
                if let Some(k) = patch.get("cam_kenar").and_then(|k| k.as_bool()) {
                    app.cam_kenar(k);
                }
                if let Some(y) = patch.get("yuz").and_then(|y| y.as_bool()) {
                    app.yuz_ayarla(y);
                }
                if let Some(h) = patch.get("imlec_hizi").and_then(|h| h.as_str()) {
                    app.imlec_hizi(h);
                }
            }
            Err(e) => self.push_web_say(&format!("Ayarlar kaydedilmedi: {e}."), true),
        }
    }

    pub(crate) fn drain_ipc(&self, app: &App) {
        let mut msgs = Vec::new();
        if let Some(ref web) = *self.web.borrow() {
            while let Ok(m) = web.rx.try_recv() {
                msgs.push(m);
            }
        }
        let recent_physical = || recent(app.physical.last(), std::time::Instant::now());
        for raw in msgs {
            let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) else { continue };
            match v["type"].as_str().unwrap_or_default() {
                "command" => {
                    if let Some(t) = v["text"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                        // Ajan kendi cubuguna tiklayip mikrofon ve ekran izlemeyi acamaz.
                        if canli_acar(t) && !recent_physical() {
                            self.push_web_say("Canlı Kontrolü yalnız sen açabilirsin: düğmeye kendin bas.", true);
                            continue;
                        }
                        self.istendi.set(true);
                        app.emit(UiEvent::Command(t.to_string()));
                    }
                }
                "mode" => {
                    let want = match v["mode"].as_str().unwrap_or_default() {
                        "guide" => Mode::Guide,
                        "drive" => Mode::Drive,
                        "dry" => Mode::DryRun,
                        _ => continue,
                    };
                    app.request_mode(want, recent_physical());
                }
                "chat_toggle" => app.emit(UiEvent::ChatModeToggle),
                "mic_toggle" => app.emit(UiEvent::MicToggle),
                "mic_hold_start" => {
                    self.mic_web.set(Some(std::time::Instant::now()));
                    app.emit(UiEvent::MicHoldStart);
                }
                // `mic_yokla` birakmayi once gorduyse ikinci kez bildirilmez.
                "mic_hold_end" if self.mic_web.take().is_some() => app.emit(UiEvent::MicHoldEnd),
                "mic_tap" if self.mic_web.take().is_some() => app.emit(UiEvent::MicTap),
                "stop" => app.request_stop(),
                "resume" => app.request_resume(recent_physical()),
                "clear_overlay" => app.overlay.borrow_mut().clear(),
                "settings" => app.emit(UiEvent::OpenSettings),
                "load_settings" => self.send_settings_to_web(),
                "save_settings" => {
                    if let Some(patch) = v.get("data").and_then(serde_json::Value::as_object) {
                        self.save_settings_from_web(app, patch);
                    }
                }
                "load_history" => self.send_history_to_web(),
                "read_clipboard" => self.send_clipboard_to_web(),
                "open_file" if recent_physical() => {
                    if let Some(a) = v["path"].as_str().and_then(crate::dosya::acma) {
                        let _ = crate::dosya::gezgin(&a).spawn();
                    }
                }
                "vram_bosalt" => app.emit(UiEvent::Command("/vram bosalt".into())),
                "clear_chat" => app.emit(UiEvent::Command("/temizle".into())),
                "toggle_theme" => {
                    let next = if app.theme.get().dark { LIGHT } else { DARK };
                    app.theme.set(next);
                    self.restyle(app);
                }
                "hide" => {
                    self.hide();
                    app.sync();
                }
                "drag" => unsafe {
                    let _ = ReleaseCapture();
                    SendMessageW(self.hwnd, WM_NCLBUTTONDOWN, WPARAM(HTCAPTION as usize), LPARAM(0));
                },
                "move" => {
                    if let (Some(dx), Some(dy)) = (v["dx"].as_i64(), v["dy"].as_i64()) {
                        let cur = self.rect();
                        unsafe {
                            let _ = SetWindowPos(
                                self.hwnd,
                                None,
                                cur.x + dx as i32,
                                cur.y + dy as i32,
                                0,
                                0,
                                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                            );
                        }
                    }
                }
                "move_end" => {
                    self.save_place(app);
                    self.update_ambient(true);
                }
                "resize" => {
                    if let Some(h) = v["height"].as_i64() {
                        let w = v["width"].as_i64().unwrap_or(WEB_W_DP as i64);
                        self.resize_web(app, w as i32, h as i32);
                    }
                }
                _ => {}
            }
        }
    }

    /// Sayfa dugmenin birakildigini gormeyebilir (odak baska pencereye gecti, sayfa askida). Basili
    /// tutma suruyorsa true.
    pub(crate) fn mic_yokla(&self, app: &App) -> bool {
        let Some(bas) = self.mic_web.get() else { return false };
        if fare_basili() || bas.elapsed() < std::time::Duration::from_millis(100) {
            return true;
        }
        self.mic_web.set(None);
        app.emit(birakma_olayi(bas.elapsed()));
        false
    }

    /// Dinleme gostergesi; gizliyken sayfaya hicbir sey gonderilmez (gorununce `sync_web` duzeltir).
    pub(crate) fn dinleme_yansit(&self, d: Option<(u32, f32)>, saniye_degisti: bool) {
        if !self.visible.get() {
            return;
        }
        let Some(ref web) = *self.web.borrow() else {
            if saniye_degisti {
                redraw(self.hwnd);
            }
            return;
        };
        let _ = web.view.evaluate_script(&match d {
            Some((sn, seviye)) => format!("window.ajanDinleme && window.ajanDinleme({sn},{seviye:.2});"),
            None => "window.ajanDinleme && window.ajanDinleme(null);".to_owned(),
        });
    }

    /// Ajan sesli okurken sohbetteki yuzun agzi da oynar.
    pub(crate) fn konusma_yansit(&self, app: &App) {
        let duzey = if app.yuz.get() && self.visible.get() { (app.cfg.konusma)() } else { None };
        if duzey == self.konusma.replace(duzey) {
            return;
        }
        let Some(ref web) = *self.web.borrow() else { return };
        let _ = web.view.evaluate_script(&match duzey {
            Some(d) => format!("window.ajanKonusma && window.ajanKonusma({d:.2});"),
            None => "window.ajanKonusma && window.ajanKonusma(null);".to_owned(),
        });
    }

    pub(crate) fn push_onizleme(&self, metin: &str) {
        if !self.visible.get() {
            return;
        }
        let Some(ref web) = *self.web.borrow() else { return };
        let _ = web
            .view
            .evaluate_script(&format!("window.ajanOnizleme && window.ajanOnizleme({});", serde_json::json!(metin)));
    }

    pub(crate) fn rect(&self) -> Rect {
        let mut r = RECT::default();
        let _ = unsafe { GetWindowRect(self.hwnd, &mut r) };
        from_win(r)
    }

    fn set_dpi(&self, app: &App, dpi: u32) {
        if self.dpi.replace(dpi) == dpi {
            return;
        }
        let l = bar_layout(dpi, line_height(dpi));
        self.layout.set(l);
        let (win_w, win_h) = self.web_dims(dpi).unwrap_or((l.w, l.h));
        unsafe {
            let font = CreateFontW(-px(16, dpi), 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, w!("Segoe UI"));
            SendMessageW(self.edit, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
            let old = self.font.replace(font);
            if !old.is_invalid() {
                let _ = DeleteObject(old);
            }
            let margins = EC_LEFTMARGIN | EC_RIGHTMARGIN;
            SendMessageW(self.edit, EM_SETMARGINS, WPARAM(margins as usize), LPARAM(0));
            let e = l.edit;
            let _ = SetWindowPos(self.edit, None, e.x, e.y, e.w, e.h, SWP_NOZORDER | SWP_NOACTIVATE);
            let _ = SetWindowPos(self.hwnd, None, 0, 0, win_w, win_h, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
        if let Some(ref web) = *self.web.borrow() {
            let _ = web.view.set_bounds(wry::Rect {
                position: wry::dpi::PhysicalPosition::new(0, 0).into(),
                size: wry::dpi::PhysicalSize::new(win_w as u32, win_h as u32).into(),
            });
            glass_window(self.hwnd, app.tema().dark);
        } else {
            round(self.hwnd, &app.theme.get(), win_w, win_h, px(18, dpi));
        }
    }

    pub(crate) fn restyle(&self, app: &App) {
        let t = app.theme.get();
        let l = self.layout.get();
        let dpi = self.dpi.get().max(96);
        let (win_w, win_h) = self.web_dims(dpi).unwrap_or((l.w, l.h));
        unsafe {
            let old = self.brush.replace(CreateSolidBrush(colorref(t.bg)));
            if !old.is_invalid() {
                let _ = DeleteObject(old);
            }
            let _ = InvalidateRect(self.edit, None, true);
        }
        if self.web.borrow().is_some() {
            glass_window(self.hwnd, app.tema().dark);
        } else {
            round(self.hwnd, &t, win_w, win_h, px(18, dpi));
        }
        self.sync_web(app);
        redraw(self.hwnd);
    }

    pub(crate) fn toggle(&self, app: &App) {
        if self.visible.get() && same(unsafe { GetForegroundWindow() }, self.hwnd) {
            self.hide();
        } else {
            self.show(app, true);
        }
    }

    pub(crate) fn show(&self, app: &App, focus: bool) {
        if !self.visible.get() {
            let all = screens();
            let (cx, cy) = cursor();
            let Some(home) = screen_at(&all, cx, cy) else { return };
            let saved = self.place.get();
            let s = saved.and_then(|(x, y)| all.iter().find(|s| s.area.contains(x, y)).copied()).unwrap_or(home);
            let s = app.ada_pencere.get().filter(|_| app.ada.get()).and_then(|a| a.konum()).map_or(s, |a| a.0);
            self.set_dpi(app, s.dpi);
            let l = self.layout.get();
            let (win_w, win_h) = self.web_dims(s.dpi).unwrap_or((l.w, l.h));
            let (mut x, mut y) = if saved.is_some() || self.web.borrow().is_none() {
                place_bar(saved, win_w, win_h, &all, &s)
            } else {
                // Varsayilan yer: gorev cubugunun hemen ustu, alt orta (tarayici sekmelerini kapatmaz).
                let r = s.work;
                clamp_into(r.x + (r.w - win_w) / 2, r.y + r.h - win_h - px(20, s.dpi), win_w, win_h, r)
            };
            if let Some((_, ax, ay)) = app.ada_pencere.get().filter(|_| app.ada.get()).and_then(|a| a.altinda(win_w, win_h)) {
                (x, y) = (ax, ay);
            }
            if app.cfg.offscreen {
                (x, y) = (-20_000, -20_000);
            }
            self.visible.set(true);
            self.istendi.set(false);
            unsafe {
                let flags = SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW;
                let _ = SetWindowPos(self.hwnd, HWND_TOPMOST, x, y, 0, 0, flags);
            }
        }
        self.resume_web();
        if focus && !app.cfg.offscreen {
            // Sayfa kullanicinin simdi geldigi uygulamanin onerilerini gostersin.
            self.prev.set(other_foreground().or(self.prev.get()));
        }
        self.sync_web(app);
        for (m, son) in self.birikmis.take() {
            self.push_web_say(&m, son);
        }
        self.update_ambient(true);
        if focus && !app.cfg.offscreen {
            unsafe {
                let _ = SetForegroundWindow(self.hwnd);
            }
            if let Some(ref web) = *self.web.borrow() {
                let _ = web.view.focus();
                let _ = web.view.evaluate_script("window.ajanFocus && window.ajanFocus();");
            } else {
                unsafe {
                    let _ = SetFocus(self.edit);
                }
            }
        }
        paint_now(app, self.hwnd);
        paint_now(app, self.edit);
    }

    pub(crate) fn yield_focus(&self) {
        if self.visible.get() {
            give_back(self.hwnd, self.prev.get());
        }
    }

    pub(crate) fn hide(&self) {
        if self.visible.replace(false) {
            give_back(self.hwnd, self.prev.get());
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            self.suspend_web();
            self.hover.set(None);
        }
    }

    fn text(&self) -> Vec<u16> {
        unsafe {
            let mut b = vec![0u16; GetWindowTextLengthW(self.edit) as usize + 1];
            let n = GetWindowTextW(self.edit, &mut b) as usize;
            b.truncate(n);
            b
        }
    }
    fn set_text(&self, s: &str) {
        let t = wide(s);
        unsafe {
            let _ = SetWindowTextW(self.edit, PCWSTR(t.as_ptr()));
            SendMessageW(self.edit, EM_SETSEL, WPARAM(t.len()), LPARAM(t.len() as isize));
        }
    }
    fn selection(&self) -> (u32, u32) {
        let (mut a, mut b) = (0u32, 0u32);
        let (pa, pb) = (&mut a as *mut u32 as usize, &mut b as *mut u32 as isize);
        unsafe { SendMessageW(self.edit, EM_GETSEL, WPARAM(pa), LPARAM(pb)) };
        (a, b)
    }
    fn insert(&self, s: &str) {
        let t = wide(s);
        unsafe { SendMessageW(self.edit, EM_REPLACESEL, WPARAM(1), LPARAM(t.as_ptr() as isize)) };
    }

    fn submit(&self, app: &App) {
        let text = String::from_utf16_lossy(&self.text()).trim().to_owned();
        if text.is_empty() {
            return;
        }
        self.history.borrow_mut().push(&text);
        self.set_text("");
        app.say("");
        // Ajan on plandaki uygulamada calisacak: odak geri verilir, cubuk durumu gostermeye devam eder.
        give_back(self.hwnd, self.prev.get());
        app.emit(UiEvent::Command(text));
    }

    /// Yazi alanina gelen tus; true: islendi.
    fn key(&self, app: &App, vk: VIRTUAL_KEY) -> bool {
        let ctrl = unsafe { GetKeyState(i32::from(VK_CONTROL.0)) } < 0;
        match vk {
            // Ajan kendi cubuguna yazip kendine komut veremez.
            VK_RETURN if origin() == Origin::Injected => {}
            VK_RETURN => self.submit(app),
            VK_ESCAPE => {
                self.hide();
                app.sync();
            }
            VK_UP | VK_DOWN => {
                let now = String::from_utf16_lossy(&self.text());
                let next = {
                    let mut h = self.history.borrow_mut();
                    if vk == VK_UP { h.up(&now) } else { h.down() }
                };
                if let Some(s) = next {
                    self.set_text(&s);
                }
            }
            VK_A if ctrl => unsafe {
                SendMessageW(self.edit, EM_SETSEL, WPARAM(0), LPARAM(-1));
            },
            VK_BACK if ctrl => {
                let (a, b) = self.selection();
                if a == b {
                    let start = word_start(&self.text(), a as usize);
                    unsafe { SendMessageW(self.edit, EM_SETSEL, WPARAM(start), LPARAM(a as isize)) };
                }
                self.insert("");
            }
            _ => return false,
        }
        true
    }

    fn paste(&self) {
        unsafe {
            if OpenClipboard(self.edit).is_err() {
                return;
            }
            let text = GetClipboardData(13 /* CF_UNICODETEXT */).ok().and_then(|h| {
                let mem = HGLOBAL(h.0);
                let p = GlobalLock(mem) as *const u16;
                if p.is_null() {
                    return None;
                }
                // Blogun boyu asilmaz; sonlandirici olmayabilir.
                let all = std::slice::from_raw_parts(p, (GlobalSize(mem) / 2).min(MAX_TEXT));
                let end = all.iter().position(|&c| c == 0).unwrap_or(all.len());
                let s = String::from_utf16_lossy(&all[..end]);
                let _ = GlobalUnlock(mem);
                Some(s)
            });
            let _ = CloseClipboard();
            if let Some(s) = text {
                self.insert(&pasted(&s));
            }
        }
    }

    fn edit_menu(&self, app: &App) {
        let (a, b) = self.selection();
        let some = a != b;
        let item = |id, label: &str, on| Item::entry(id, label).enabled(on);
        let undo = unsafe { SendMessageW(self.edit, EM_CANUNDO, WPARAM(0), LPARAM(0)) }.0 != 0;
        let items = [
            item(1, "Geri al", undo),
            Item::Line,
            item(2, "Kes", some),
            item(3, "Kopyala", some),
            item(4, "Yapıştır", unsafe { IsClipboardFormatAvailable(13) }.is_ok()),
            Item::Line,
            item(5, "Tümünü seç", !self.text().is_empty()),
        ];
        let Some((id, _)) = tepsi::popup(app, self.hwnd, &items) else { return };
        unsafe {
            match id {
                1 => SendMessageW(self.edit, EM_UNDO, WPARAM(0), LPARAM(0)),
                2 => SendMessageW(self.edit, WM_CUT, WPARAM(0), LPARAM(0)),
                3 => SendMessageW(self.edit, WM_COPY, WPARAM(0), LPARAM(0)),
                4 => SendMessageW(self.edit, WM_PASTE, WPARAM(0), LPARAM(0)),
                _ => SendMessageW(self.edit, EM_SETSEL, WPARAM(0), LPARAM(-1)),
            };
        }
    }

    fn placeholder(&self, app: &App) {
        if !self.text().is_empty() {
            return;
        }
        unsafe {
            let dc = GetDC(self.edit);
            let old = SelectObject(dc, self.font.get());
            SetTextColor(dc, colorref(app.theme.get().dim));
            SetBkMode(dc, TRANSPARENT);
            let s: Vec<u16> = "Ne yapayım?".encode_utf16().collect();
            let _ = TextOutW(dc, 0, 0, &s);
            SelectObject(dc, old);
            ReleaseDC(self.edit, dc);
        }
    }

    fn hit(&self, x: i32, y: i32) -> Option<Button> {
        let l = self.layout.get();
        if l.mode_btn.contains(x, y) {
            Some(Button::Mode)
        } else if l.clear.contains(x, y) {
            Some(Button::Clear)
        } else if l.chat.contains(x, y) {
            Some(Button::Chat)
        } else if l.mic.contains(x, y) {
            Some(Button::Mic)
        } else {
            l.stop.contains(x, y).then_some(Button::Stop)
        }
    }
    fn set_hover(&self, h: Option<Button>) {
        if self.hover.replace(h) != h {
            redraw(self.hwnd);
        }
    }
    fn up(&self, app: &App, x: i32, y: i32) {
        let pressed = self.pressed.take();
        let mic_down = self.mic_down.take();
        unsafe {
            let _ = ReleaseCapture();
        }
        if let Some(bas) = mic_down {
            app.emit(birakma_olayi(bas.elapsed()));
            return;
        }
        let Some((which, seq)) = pressed.filter(|(b, _)| self.hit(x, y) == Some(*b)) else { return };
        let injected = origin() == Origin::Injected;
        match which {
            Button::Mode => {
                let next = match app.mode.get() {
                    Mode::Drive => Mode::Guide,
                    _ => Mode::Drive,
                };
                let same = seq.is_some() && app.physical.last().map(|p| p.seq) == seq;
                app.request_mode(next, same && !injected);
            }
            Button::Clear if !injected => {
                app.overlay.borrow_mut().clear();
                app.say("");
            }
            Button::Clear => {}
            Button::Chat if !injected => app.emit(UiEvent::ChatModeToggle),
            Button::Chat => {}
            Button::Stop if app.view() == Status::Stopped => {
                let same = seq.is_some() && app.physical.last().map(|p| p.seq) == seq;
                app.request_resume(same && !injected);
            }
            Button::Stop => app.request_stop(),
            Button::Mic if !injected => app.emit(UiEvent::MicToggle),
            Button::Mic => {}
        }
    }

    fn save_place(&self, app: &App) {
        let r = self.rect();
        if let Some(a) = app.ada_pencere.get().filter(|_| app.ada.get()) {
            a.yer_sec(app, r.center().0, r.y);
            return;
        }
        self.place.set(Some((r.x, r.y)));
        if let Some(f) = &app.cfg.place_file {
            if let Some(d) = f.parent() {
                let _ = std::fs::create_dir_all(d);
            }
            let _ = std::fs::write(f, format!("{} {}", r.x, r.y));
        }
    }

    fn message(&self, app: &App, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<isize> {
        let (x, y) = point(lp);
        match msg {
            WM_PAINT => {
                let (t, l) = (app.theme.get(), self.layout.get());
                let note = match app.dinleme.get() {
                    Some((sn, _)) if sn > 0 => format!("Dinliyorum · {}:{:02}", sn / 60, sn % 60),
                    _ => app.note.borrow().clone(),
                };
                let look = Look {
                    status: app.view(),
                    mode: app.mode.get(),
                    chat_mode: app.chat_mode.get(),
                    note: &note,
                    hover: self.hover.get(),
                    dpi: self.dpi.get(),
                };
                paint_window(app, self.hwnd, |p| draw(&app.gfx, p, &t, &l, &look));
            }
            WM_ERASEBKGND => return Some(1),
            // Dugme disindaki her yer tutma yeridir.
            WM_NCHITTEST => {
                let o = to_screen(self.hwnd, Rect::default());
                let on = self.hit(x - o.x, y - o.y).is_some();
                return Some(if on { HTCLIENT } else { HTCAPTION } as isize);
            }
            WM_NCLBUTTONDBLCLK | WM_NCRBUTTONDOWN | WM_NCRBUTTONUP => {}
            WM_EXITSIZEMOVE => self.save_place(app),
            WM_MOUSEACTIVATE => {
                let ((cx, cy), o) = (cursor(), to_screen(self.hwnd, Rect::default()));
                if !self.layout.get().edit.contains(cx - o.x, cy - o.y) {
                    return Some(MA_NOACTIVATE as isize);
                }
                self.prev.set(other_foreground().or(self.prev.get()));
                return Some(MA_ACTIVATE as isize);
            }
            WM_SETFOCUS => unsafe {
                let _ = SetFocus(self.edit);
            },
            WM_CTLCOLOREDIT => unsafe {
                let (dc, t) = (HDC(wp.0 as _), app.theme.get());
                SetTextColor(dc, colorref(t.text));
                SetBkColor(dc, colorref(t.bg));
                return Some(self.brush.get().0 as isize);
            },
            // Yer tutucu yazi bos/dolu gecisinde silinir.
            WM_COMMAND if (wp.0 >> 16) as u32 == EN_CHANGE => {
                let empty = unsafe { GetWindowTextLengthW(self.edit) } == 0;
                if self.was_empty.replace(empty) != empty {
                    unsafe {
                        let _ = InvalidateRect(self.edit, None, true);
                    }
                }
            }
            WM_MOUSEMOVE => {
                self.pointer.moved();
                track_leave(self.hwnd);
                self.set_hover(self.hit(x, y));
            }
            WM_MOUSELEAVE => self.set_hover(None),
            WM_LBUTTONDOWN => {
                if let Some(b) = self.hit(x, y) {
                    let l = self.layout.get();
                    let rect = match b {
                        Button::Mode => l.mode_btn,
                        Button::Clear => l.clear,
                        Button::Chat => l.chat,
                        Button::Mic => l.mic,
                        Button::Stop => l.stop,
                    };
                    let a = click_attempt(self.hwnd, x, y, self.pointer.by_agent());
                    let seq = real_click(to_screen(self.hwnd, rect), &a, app.physical.last()).ok().map(|p| p.seq);
                    self.pressed.set(Some((b, seq)));
                    if b == Button::Mic && origin() != Origin::Injected && app.view() != Status::Listening {
                        self.mic_down.set(Some(std::time::Instant::now()));
                        app.emit(UiEvent::MicHoldStart);
                    }
                    unsafe { SetCapture(self.hwnd) };
                }
            }
            WM_LBUTTONUP => self.up(app, x, y),
            WM_CAPTURECHANGED => {
                self.pressed.set(None);
                if let Some(bas) = self.mic_down.take() {
                    app.emit(birakma_olayi(bas.elapsed()));
                }
            }
            WM_ENTERIDLE | WM_MENUSELECT => {
                app.tray.menu_seen(msg, lp);
                return None;
            }
            WM_DPICHANGED => {
                let dpi = (wp.0 & 0xFFFF) as u32;
                if dpi != self.dpi.get() {
                    let r = unsafe { *(lp.0 as *const RECT) };
                    self.set_dpi(app, dpi);
                    let flags = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
                    let _ = unsafe { SetWindowPos(self.hwnd, None, r.left, r.top, 0, 0, flags) };
                    redraw(self.hwnd);
                }
            }
            WM_CLOSE => {
                self.hide();
                app.sync();
            }
            _ => return None,
        }
        Some(0)
    }

    fn edit_message(&self, app: &App, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<isize> {
        match msg {
            WM_KEYDOWN if self.key(app, VIRTUAL_KEY(wp.0 as u16)) => Some(0),
            // Tusun kendisi islendi; karakteri bip sesi cikarir.
            WM_CHAR if matches!(wp.0, 0x01 | 0x0A | 0x0D | 0x1B | 0x7F) => Some(0),
            WM_PASTE => {
                self.paste();
                Some(0)
            }
            WM_CONTEXTMENU => {
                self.edit_menu(app);
                Some(0)
            }
            WM_PAINT => {
                let r = unsafe { original(self.edit, msg, wp, lp) };
                self.placeholder(app);
                Some(r.0)
            }
            _ => None,
        }
    }
}

impl Drop for Bar {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteObject(self.font.get());
            let _ = DeleteObject(self.brush.get());
        }
    }
}

pub(crate) unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    guarded(hwnd, msg, wp, lp, |a| a.bar.get().and_then(|b| b.message(a, msg, wp, lp)))
}
/// EDIT'in kendi yordami.
unsafe fn original(edit: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let old = std::mem::transmute::<isize, WNDPROC>(GetWindowLongPtrW(edit, GWLP_USERDATA));
    CallWindowProcW(old, edit, msg, wp, lp)
}
unsafe extern "system" fn edit_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    guarded(hwnd, msg, wp, lp, |a| {
        let done = a.bar.get().and_then(|b| b.edit_message(a, msg, wp, lp));
        Some(done.unwrap_or_else(|| original(hwnd, msg, wp, lp).0))
    })
}

/// Pencere cevresindeki 10 noktadan baskin RGB ve parlaklik ornekler (~0.1 ms).
fn sample_behind_rect(r: Rect) -> Option<(u8, u8, u8, u8)> {
    if r.w <= 0 || r.h <= 0 {
        return None;
    }
    unsafe {
        let dc = GetDC(HWND::default());
        if dc.is_invalid() {
            return None;
        }
        // Pencerenin dis kenarindan 6 px uzaktan ornekler (kendi penceremizle karismaz).
        let pts = [
            (r.x + r.w / 6, r.y - 6),
            (r.x + r.w / 2, r.y - 6),
            (r.x + r.w * 5 / 6, r.y - 6),
            (r.x - 6, r.y + r.h / 2),
            (r.x + r.w + 6, r.y + r.h / 2),
            (r.x + r.w / 4, r.y + r.h + 6),
            (r.x + r.w * 3 / 4, r.y + r.h + 6),
        ];
        let (mut sr, mut sg, mut sb, mut count) = (0u32, 0u32, 0u32, 0u32);
        for (px, py) in pts {
            let c = GetPixel(dc, px, py).0;
            if c != 0xFFFF_FFFF {
                sr += c & 0xFF;
                sg += (c >> 8) & 0xFF;
                sb += (c >> 16) & 0xFF;
                count += 1;
            }
        }
        let _ = ReleaseDC(HWND::default(), dc);
        if count == 0 {
            return None;
        }
        let (r, g, b) = ((sr / count) as u8, (sg / count) as u8, (sb / count) as u8);
        let luma = ((299u32 * r as u32 + 587u32 * g as u32 + 114u32 * b as u32) / 1000) as u8;
        Some((r, g, b, luma))
    }
}

/// Oneriler programin adina gore secilir; taninmiyorsa (ornegin magaza uygulamasi) basliga bakilir.
fn cip_adi<'a>(program: &'a str, baslik: &'a str) -> &'a str {
    use crate::cipler::cipler_icin;
    if cipler_icin(program) == cipler_icin("") { baslik } else { program }
}
/// Pencerenin programi, uzantisiz: "SLDWORKS", "chrome".
fn program_adi(hwnd: HWND) -> Option<String> {
    let (mut pid, mut b, mut n) = (0, [0u16; 1024], 1024u32);
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let r = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n);
        let _ = CloseHandle(p);
        r.ok()?;
    }
    let yol = String::from_utf16_lossy(&b[..n as usize]);
    std::path::Path::new(&yol).file_stem().map(|a| a.to_string_lossy().into_owned())
}

fn window_title_short(hwnd: HWND) -> Option<String> {
    let mut buf = [0u16; 128];
    let n = unsafe { GetWindowTextW(hwnd, &mut buf) };
    if n <= 0 {
        return None;
    }
    let full = String::from_utf16_lossy(&buf[..n as usize]);
    let part = full.rsplit(" - ").next().unwrap_or(&full).trim();
    let short: String = part.chars().take(24).collect();
    if short.is_empty() { None } else { Some(short) }
}

fn read_clipboard_text() -> Option<String> {
    unsafe {
        if OpenClipboard(HWND::default()).is_err() {
            return None;
        }
        let res = (|| {
            let h = GetClipboardData(13).ok()?; // CF_UNICODETEXT
            let ptr = GlobalLock(HGLOBAL(h.0 as _)) as *const u16;
            if ptr.is_null() {
                return None;
            }
            let all = std::slice::from_raw_parts(ptr, (GlobalSize(HGLOBAL(h.0 as _)) / 2).min(4000));
            let len = all.iter().position(|&c| c == 0).unwrap_or(all.len());
            let s = String::from_utf16_lossy(&all[..len]);
            let _ = GlobalUnlock(HGLOBAL(h.0 as _));
            Some(s)
        })();
        let _ = CloseClipboard();
        res
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn oneriler_programa_gore() {
        use crate::cipler::cipler_icin;
        // "SOLIDWORKS 2024 - [Parca1.SLDPRT]" basligindan yalniz belge adi kalir.
        assert_eq!(cipler_icin(cip_adi("SLDWORKS", "[Parca1.SLDPRT]")), cipler_icin("solidworks"));
        assert_eq!(cipler_icin(cip_adi("ApplicationFrameHost", "WhatsApp")), cipler_icin("whatsapp"));
        let app = crate::canli::local_app();
        let ad = program_adi(app.hub.get()).unwrap();
        assert!(ad.starts_with("arayuz"), "{ad}");
    }
    #[test]
    fn sozcuk_silme() {
        let s: Vec<u16> = "merhaba güzel  dünya".encode_utf16().collect();
        assert_eq!(word_start(&s, s.len()), 15);
        assert_eq!(word_start(&s, 15), 8);
        assert_eq!(word_start(&s, 3), 0);
        assert_eq!(word_start(&s, 0), 0);
    }
    #[test]
    fn sayfada_yalniz_nonce_tasiyan_betik_var() {
        let s = sayfa();
        assert!(!s.contains("AJAN_NONCE") && s != sayfa());
        let nonce = s.split("script-src 'nonce-").nth(1).and_then(|k| k.split('\'').next()).unwrap();
        assert_eq!(nonce.len(), 32);
        assert_eq!(s.matches("<script").count(), 1);
        assert!(s.contains(&format!("<script nonce=\"{nonce}\">")));
        assert!(!s.contains("unsafe-eval") && !s.contains("script-src 'unsafe"));
    }
    /// Sayfadaki islevin kendisi calisir; node yoksa yalniz kaynaga bakilir.
    #[test]
    fn model_metni_oznitelik_acamaz() {
        let s = include_str!("sayfa.html").replace("\r\n", "\n");
        let islev = s.split("function renderMd").nth(1).and_then(|k| k.split("\n}\n").next()).unwrap();
        assert!(islev.contains("&quot;") && islev.contains("&#39;"));
        let dene = r#"
const saldiri = [
  '`C:\\x" onmouseover="alert(1)" a="`', "`C:\\x' onclick='alert(1)`", '`C:\\x"><img src=x onerror=alert(1)>`',
  '**`C:\\a" onfocus=alert(1) autofocus b="**`', '- `C:\\x" style="x`\n- *`C:\\y" z="*`', '<script>alert(1)</script>',
];
for (const m of saldiri) {
  const h = renderMd(m);
  // Kendi etiketlerimiz cikinca geriye ne etiket ne tirnak kalir.
  const kalan = h.replace(/<button class="file-link" type="button" data-path="[^"]*" title="Açmak için tıkla">/g, "")
    .replace(/<\/?(button|code|strong|em|ul|li|br)>/g, "");
  if (/[<>"']/.test(kalan)) { console.log("DELINDI: " + h); process.exit(1); }
}
const yol = /data-path="([^"]*)"/.exec(renderMd("aç: `C:\\O'Brien & co\\a.txt`"))[1];
if (yol !== "C:\\O&#39;Brien &amp; co\\a.txt") { console.log("yol: " + yol); process.exit(1); }
// Kod ve yol icindeki `*` bicim sayilmaz, satir asan yol etiketi bolmez, `*` maddeleri egik yaziya donmez.
for (const [m, b] of [
  ["`a*b*c`", "<code>a*b*c</code>"], ["2 * 3 * 4", "2 * 3 * 4"], ["**kalın `x*y`**", "<strong>kalın <code>x*y</code></strong>"],
  ["* bir\n* iki", "<ul><li>bir</li><li>iki</li></ul>"], ["*eğik* ve **kalın**", "<em>eğik</em> ve <strong>kalın</strong>"],
]) if (renderMd(m) !== b) { console.log(m + " => " + renderMd(m)); process.exit(1); }
const bolunen = renderMd("`C:\\a\n- b`");
if (/data-path="[^"]*</.test(bolunen)) { console.log(bolunen); process.exit(1); }
"#;
        let betik = format!("function renderMd{islev}\n}}\n{dene}");
        let Ok(o) = std::process::Command::new("node").args(["-e", &betik]).output() else { return };
        assert!(o.status.success(), "{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    }
    /// Sayfanin betigi sahte bir belgeyle bastan sona calisir; node yoksa atlanir.
    #[test]
    fn dinleme_gostergesi_canli_ve_temizlenir() {
        let s = include_str!("sayfa.html").replace("\r\n", "\n");
        let betik = s.split("<script nonce=\"AJAN_NONCE\">").nth(1).and_then(|k| k.split("</script>").next()).unwrap();
        let on = r#"
const olaylar = {}, giden = [];
class Oge {
  constructor(id) { this.id = id; this.s = new Set(); this.cocuk = []; this.style = { d: {}, setProperty(k, v) { this.d[k] = v; } };
    this.textContent = ""; this.value = ""; this.dataset = {}; this.dinle = {}; this.scrollHeight = 32; this.parent = null;
    const s = this.s;
    this.classList = { add: (c) => s.add(c), remove: (c) => s.delete(c), contains: (c) => s.has(c),
      toggle: (c, v) => { const y = v === undefined ? !s.has(c) : v; if (y) s.add(c); else s.delete(c); return y; } }; }
  set className(v) { this.s.clear(); v.split(/\s+/).filter(Boolean).forEach((c) => this.s.add(c)); }
  get className() { return [...this.s].join(" "); }
  set innerHTML(v) { this.html = v; this.cocuk = v.includes("pulse-dot") ? [new Oge(), new Oge()] : []; }
  get lastChild() { return this.cocuk[this.cocuk.length - 1]; }
  get lastElementChild() { return this.lastChild; }
  append(...a) { a.forEach((x) => this.appendChild(x)); }
  appendChild(x) { x.parent = this; this.cocuk.push(x); return x; }
  remove() { if (this.parent) this.parent.cocuk = this.parent.cocuk.filter((x) => x !== this); }
  querySelector(q) { const c = q.split(".").filter(Boolean); return this.cocuk.find((x) => c.every((k) => x.s.has(k))) || null; }
  querySelectorAll() { return []; }
  addEventListener(t, f) { this.dinle[t] = f; }
  setAttribute() {} getAttribute() { return null; } closest() { return null; } focus() {}
}
const ogeler = {};
var document = { getElementById: (i) => (ogeler[i] ||= new Oge(i)), createElement: () => new Oge(), querySelectorAll: () => [],
  documentElement: new Oge() };
let kare = [];
var requestAnimationFrame = (f) => (kare.push(f), kare.length), cancelAnimationFrame = (i) => { kare[i - 1] = () => {}; };
const kareyiCiz = () => { const k = kare; kare = []; k.forEach((f) => f()); };
var window = { ipc: { postMessage: (m) => giden.push(JSON.parse(m)) }, addEventListener: (t, f) => { olaylar[t] = f; } };
let an = 1000; Date.now = () => an;
"#;
        let son = r#"
const E = (k, m) => { if (!k) { console.log("HATA: " + m); process.exit(1); } };
const el = (i) => document.getElementById(i);
const gonderilen = () => giden.splice(0).map((g) => g.type);
const durum = (s) => window.ajanState(Object.assign({ status: "listening", dinleme: true }, s));
const balon = () => el("miniBubble").classList.contains("open");
window.ajanState({ status: "ready", dinleme: false });

// Kisa tik ve basili tutma ayri olay gonderir; dinlerken tiklamak yalniz mic_toggle.
for (const d of ["btnMiniMic", "btnMic"]) {
  const bas = () => el(d).dinle.mousedown({ button: 0, stopPropagation() {} });
  gonderilen();
  bas(); an += 100; olaylar.mouseup({});
  E(gonderilen().join() === "mic_hold_start,mic_tap", d + " tik");
  bas(); an += 900; olaylar.mouseup({}); olaylar.mouseup({});
  E(gonderilen().join() === "mic_hold_start,mic_hold_end", d + " basili");
  durum(); bas(); an += 900; olaylar.mouseup({});
  E(gonderilen().join() === "mic_toggle", d + " dinlerken");
  window.ajanState({ status: "ready", dinleme: false });
}

window.ajanSay("Dinliyorum…", false); kareyiCiz(); kareyiCiz(); durum(); gonderilen();
window.ajanDinleme(0, 0.1);
E(el("miniLabel").textContent === "Dinliyorum…", "konusmadan once");
window.ajanDinleme(7, 0.42);
E(el("miniLabel").textContent === "0:07" && el("barSure").textContent === "0:07", "sure " + el("miniLabel").textContent);
E(el("miniWave").style.d["--sev"] === "0.42" && el("wave").style.d["--sev"] === "0.42", "seviye");
window.ajanDinleme(67, 0.9); durum();
E(el("miniLabel").textContent === "1:07", "durum yenilenince sure silinmez");
E(!giden.length && balon(), "gosterge pencereyi boyutlandirmaz");

window.ajanOnizleme("bir <b>iki</b>"); kareyiCiz();
E(el("miniBubbleTxt").textContent === "bir <b>iki</b>", "onizleme duz metin");
window.ajanOnizleme("sözcük ".repeat(60)); kareyiCiz();
E(el("miniBubbleTxt").textContent.length < 170 && el("miniBubbleTxt").textContent.startsWith("…"), "onizleme kuyrugu");
window.ajanDinleme(null);
E(el("miniLabel").textContent === "Dinliyorum…" && !el("miniWave").classList.contains("on"), "bitince temiz");
E(!balon() && !el("msgs").querySelector(".msg.status"), "onizleme kalmaz");
window.ajanOnizleme("geç gelen"); kareyiCiz();
E(!balon(), "gec onizleme gorunmez");

// Ardindan durum yazisi geldiyse balon kapanip acilmaz.
window.ajanDinleme(3, 0.5); window.ajanOnizleme("ara metin"); kareyiCiz(); gonderilen();
window.ajanSay("Yazıya çevriliyor…", false); window.ajanDinleme(null); kareyiCiz(); kareyiCiz();
E(balon() && el("miniBubbleTxt").textContent === "Yazıya çevriliyor…" && !giden.length, "titreme");

// Bitis iletisi kaybolsa da (cubuk gizliydi) durum temizler; kapatilan balonu onizleme acmaz.
window.ajanDinleme(3, 0.5); el("btnMiniBubbleClose").dinle.click({ stopPropagation() {} });
window.ajanOnizleme("yeni"); kareyiCiz(); E(!balon(), "kapatilan balon");
window.ajanState({ status: "ready", dinleme: false });
E(el("miniLabel").textContent === "Ajan" && !el("wave").classList.contains("canli"), "gizliyken biten dinleme");

// Konusulmadan kapatilan dinleme yazisiyla birlikte kalkar; suren isin durum yazisina dokunulmaz.
window.ajanSay("Dinliyorum…", false); kareyiCiz(); kareyiCiz(); durum(); E(balon(), "dinliyorum balonu");
window.ajanState({ status: "ready", dinleme: false });
E(!balon() && !el("msgs").querySelector(".msg.status"), "sessiz kapanis");
window.ajanSay("Dosya açılıyor…", false); kareyiCiz(); kareyiCiz(); durum(); gonderilen();
window.ajanState({ status: "working", dinleme: false, chat_mode: true });
E(balon() && el("miniBubbleTxt").textContent === "Dosya açılıyor…" && !giden.length, "is yazisi kalir");
E(el("miniLabel").textContent === "Çalışıyor…" && el("btnMiniChat").title.includes("dur"), "is surerken dinleme");

// Tekrar / Atla / Bitir yalniz okutulan cumlenin altinda.
const sa = () => document.documentElement.classList.contains("ses-ayari");
window.ajanSay("Ses ayarı 3/25 · Şunu oku: “Dosya menüsüne tıkla.”", false); kareyiCiz(); kareyiCiz();
E(sa() && balon() && el("miniBubbleTxt").textContent.startsWith("Ses ayarı 3/25"), "okutulan cumle");
window.ajanSay("Sesine göre ayarlar deneniyor… 2/9", false); E(!sa(), "olcumde dugme yok");
window.ajanSay("Ses ayarı 4/25 · Şunu oku: “Line aracını seç.”", false); E(sa(), "siradaki cumle");
window.ajanSay("Ses ayarı 4/25 · alıntı", true); E(!sa(), "yanitta dugme yok");

// Kucuk balondaki dosya baglantisi dosyayi acar.
gonderilen();
el("miniBubble").dinle.click({ target: { closest: () => ({ dataset: { path: "C:\\a.txt" } }) } });
E(giden.length === 1 && giden[0].type === "open_file" && giden[0].path === "C:\\a.txt", "balondaki dosya");

// Surukleme fiziksel piksel gonderir, kesir birikir; birakma disarida kaldiysa surmez.
window.devicePixelRatio = 1.5; gonderilen();
const hedef = { closest: () => null };
el("miniBar").dinle.mousedown({ button: 0, target: hedef, screenX: 100, screenY: 50 });
for (const x of [101, 102, 103, 104]) olaylar.mousemove({ buttons: 1, screenX: x, screenY: 50 });
E(giden.reduce((t, g) => t + g.dx, 0) === 6 && giden.every((g) => Number.isInteger(g.dx)), "surukleme " + JSON.stringify(giden));
gonderilen(); olaylar.mousemove({ buttons: 0, screenX: 300, screenY: 50 });
E(gonderilen().join() === "move_end", "birakilmis surukleme");

// Buyuk harfli ve Turkce yazilan sayfa komutlari modele gitmez.
const yaz = (m) => { gonderilen(); el("cmd").value = m; el("cmd").dinle.keydown({ key: "Enter", preventDefault() {} }); return gonderilen(); };
E(!yaz("/TEMİZLE").includes("command"), "TEMİZLE");
window.ajanState({ dark: true });
E(yaz("/tema açık").includes("toggle_theme"), "tema açık");
E(yaz("/GÖSTER").join() === "mode", "GÖSTER");

// Ayarlar gelmeden kaydedilmez; listede olmayan saglayici kaybolmaz.
gonderilen(); el("btnSettings").dinle.click(); el("btnSettingsSave").dinle.click();
E(!gonderilen().includes("save_settings"), "okunmamis ayar kaydedilmez");
var Option = class { constructor(t, v) { this.value = v; } };
for (const i of ["sProvider", "sFast", "sStrong"]) { el(i).options = []; el(i).add = (o) => el(i).options.push(o); }
el("btnSettings").dinle.click(); window.ajanSettings({ saglayici: "openai" });
E(el("sProvider").options.some((o) => o.value === "openai"), "bilinmeyen saglayici");
gonderilen(); el("btnSettingsSave").dinle.click();
E(giden.some((g) => g.type === "save_settings" && g.data.saglayici === "openai"), "kaydet");

// Yuz: ifade duruma ve cevaba uyar, ses agzi oynatir, durunca kare istenmez; ayar kapatinca eski simge.
const K = document.documentElement.classList;
var performance = { now: () => an };
const oynat = (n = 120) => { let i = 0; while (kare.length && i++ < n) { an += 16; const k = kare; kare = []; k.forEach((f) => f(an)); } return i; };
kare = []; window.ajanState({ status: "ready", dinleme: false, yuz: true }); oynat();
const duz = el("yuzBar").html;
E(K.contains("yuzlu") && duz.includes("var(--sol)") && duz === el("yuzMini").html && !/NaN|undefined/.test(duz), "yuz cizilir");
E(!kare.length, "duran yuz kare istemez");
window.ajanSay("Tamam.", true, false); oynat(); const gulen = el("yuzBar").html;
window.ajanSay("Açamadım.", true, true); oynat(); const uzgun = el("yuzBar").html;
window.ajanSay("Hangisi?", true, false); oynat(); const soran = el("yuzBar").html;
E(new Set([duz, gulen, uzgun, soran]).size === 4, "ifadeler farkli");
window.ajanKonusma(0); oynat(); const kapali = el("yuzBar").html;
window.ajanKonusma(0.9); oynat(); E(el("yuzBar").html !== kapali, "agiz sesle oynar");
window.ajanDinleme(1, 0.1); oynat(); const konusan = el("yuzBar").html;
window.ajanDinleme(1, 0); oynat(); E(el("yuzBar").html === konusan, "mikrofon agzi oynatmaz");
window.ajanKonusma(null); durum({ yuz: true }); oynat(); const dinleyen = el("yuzBar").html;
window.ajanSay("Tamam.", true, false); durum({ yuz: true }); oynat(); E(el("yuzBar").html === gulen, "surekli dinlemede sonuc gorunur");
window.ajanDinleme(2, 0.6); window.ajanDinleme(2, 0.1); oynat(); E(el("yuzBar").html !== gulen && dinleyen !== gulen, "soz baslayinca dinler");
durum({ yuz: true }); oynat(); E(!/NaN/.test(el("yuzBar").html), "dinler");
window.ajanState({ status: "ready", dinleme: false, yuz: false }); E(!K.contains("yuzlu"), "ayar kapali");

// Ipuclari dugmenin yaptigini soyler.
E(el("btnMic").title.startsWith("Konuş"), "konus ipucu");
durum({ chat_mode: false }); E(el("btnMiniMic").title.includes("yazıya çevir"), "bitir ipucu");
durum({ chat_mode: true }); E(el("btnMic").title.includes("atla"), "atla ipucu");

// Canli Kontrol: dugmeler komut yolunu kullanir, taslagi korur; gosterge yalniz canliDurum ile degisir.
window.ajanState({ status: "ready", dinleme: false, chat_mode: false });
el("btnCollapse").dinle.click();
E(!K.contains("canli-acik") && el("miniLabel").textContent === "Ajan", "canli baslangicta kapali");
gonderilen(); el("btnCanli").dinle.click();
E(el("canliPane").classList.contains("open") && el("drawer").classList.contains("open"), "canli paneli acilir");
E(!gonderilen().includes("command"), "panel acmak modu acmaz");
for (const [d, k] of [["canliAc", "ac"], ["canliOgretmen", "ogretmen"], ["canliKapat", "kapat"], ["canliSor", "durum"]]) {
  giden.length = 0; el("cmd").value = "taslak"; el(d).dinle.click();
  const g = giden.filter((x) => x.type === "command");
  E(g.length === 1 && g[0].text === "/canli " + k && el("cmd").value === "taslak", "canli " + k);
  E(!K.contains("canli-acik"), "tik gostergeyi degistirmez");
}
giden.length = 0; el("cmd").value = "/Canlı Öğretmen"; el("cmd").dinle.keydown({ key: "Enter", preventDefault() {} });
E(giden.some((x) => x.type === "command" && x.text === "/canli ogretmen"), "Turkce yazim");
giden.length = 0; window.canliDurum(1);
E(K.contains("canli-acik") && !K.contains("canli-ogretmen") && el("miniLabel").textContent === "Canlı açık", "canli gosterge");
E(/mikrofon.*ekran/.test(el("canliDurumYazi").textContent) && /mikrofon.*ekran/.test(el("miniBar").title), "mikrofon ve ekran uyarisi");
window.canliDurum(2);
E(K.contains("canli-ogretmen") && el("miniLabel").textContent === "Öğretmen" && el("canliOgretmen").classList.contains("secili"), "ogretmen");
window.ajanState({ status: "ready", dinleme: false });
E(K.contains("canli-acik") && el("miniLabel").textContent === "Öğretmen", "durum yenilenince gosterge kalir");
el("btnCollapse").dinle.click(); E(!el("canliPane").classList.contains("open") && K.contains("canli-acik"), "daraltinca gosterge kalir");
window.canliDurum(0); window.ajanState({ canli_kip: 1 }); E(K.contains("canli-acik"), "durumla gelen kip");
window.ajanState({ canli_kip: 0 });
E(!K.contains("canli-acik") && !K.contains("canli-ogretmen") && el("miniLabel").textContent === "Ajan", "canli kapandi");
E(!giden.some((x) => x.type === "command"), "gosterge komut gondermez");
process.exit(0);
"#;
        let yol = std::env::temp_dir().join(format!("ajan-sayfa-{}.js", std::process::id()));
        std::fs::write(&yol, format!("{on}\n{betik}\n{son}")).unwrap();
        let o = std::process::Command::new("node").arg(&yol).output();
        let _ = std::fs::remove_file(&yol);
        let Ok(o) = o else { return };
        assert!(o.status.success(), "{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    }
    #[test]
    fn canli_acma_kapatmadan_ayrilir() {
        for k in ["/canli ac", "/canli ogretmen", "/canli", "/CANLI  ac", "Canlı kontrolü aç", "ajan, öğretmen moduna geç", "ajan /canli ac"] {
            assert!(canli_acar(k), "{k}");
        }
        for k in ["/canli kapat", "/canli durum", "/canlilar", "canli ac", "/vram", "canlı kontrolü kapat", "canlı konuşalım"] {
            assert!(!canli_acar(k), "{k}");
        }
    }
    #[test]
    fn kisa_basis_tik_uzun_basis_basili_tutma() {
        let ms = std::time::Duration::from_millis;
        assert_eq!(birakma_olayi(ms(349)), UiEvent::MicTap);
        assert_eq!(birakma_olayi(ms(350)), UiEvent::MicHoldEnd);
    }
    #[test]
    fn yapistirma_tek_satir() {
        assert_eq!(pasted("  bir\r\n\r\n iki\tüç\u{202e}"), "bir iki üç⟨U+202E⟩");
    }
}
