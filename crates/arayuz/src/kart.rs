//! Onay karti. Odak almadan acilir; karar `onay::judge`indir, burasi yalniz gozlem toplar.
use crate::cizim::*;
use crate::metin::visible;
use crate::onay::{judge, Gate, Refusal, Via, SETTLE};
use crate::pencere::*;
use crate::yerlesim::*;
use giris::PhysicalKind;
use ortak::{ConfirmRequest, Rect, Result};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::mpsc::SyncSender;
use std::time::Instant;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub(crate) const CLASS: PCWSTR = w!("Ajan.Arayuz.Onay");
/// Bundan uzun metin tam gosterilemez; gosterilemeyen sey onaylatilmaz.
const MAX_DETAIL: usize = 40_000;
const MAX_TITLE: usize = 160;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Choice {
    Deny,
    Allow,
}

/// Kartin cizilen hali; pencereden bagimsiz.
pub(crate) struct Face {
    pub dpi: u32,
    pub layout: CardLayout,
    title: Text,
    detail: Text,
    hints: [Text; 2],
    buttons: [Text; 2],
}
impl Face {
    pub(crate) fn new(g: &Gfx, req: &ConfirmRequest, hotkey: Option<&str>, dpi: u32, work_h: i32) -> Result<Self> {
        let (tw, dw) = card_text_widths(dpi);
        let (mut title, mut detail) = (visible(req.title.trim()).replace('\n', " "), visible(&req.detail));
        if title.chars().count() > MAX_TITLE {
            // Uzun basligin tamami kaydirilan metinde gorunur.
            detail = format!("{title}\n\n{detail}");
            title = title.chars().take(MAX_TITLE - 1).chain(['…']).collect();
        }
        if detail.chars().count() > MAX_DETAIL {
            return Err(ortak::Error::Unsupported("onay metni çok uzun".into()));
        }
        let hint = match (req.needs_click, hotkey) {
            (true, _) => "İzin yalnız fareyle verilir.".to_owned(),
            (false, Some(k)) => format!("Klavye: {k} ile karta geç, Sekme ile seç, Enter'a bas."),
            (false, None) => "Klavye için önce karta tıkla, sonra Sekme ve Enter.".to_owned(),
        };
        let small = |s: &str| g.text(s, font(12.0), dpi, tw as f32, false);
        let button = |s: &str| g.text(s, bold(13.5), dpi, tw as f32, true);
        let title = g.text(&title, bold(16.0), dpi, tw as f32, false)?;
        let detail = g.text(&detail, font(13.5), dpi, dw as f32, false)?;
        let hints = [small(&hint)?, small("İzin vermek için önce metni sonuna kadar kaydır.")?];
        let hint_h = hints.iter().fold(0.0f32, |a, t| a.max(t.h)).ceil() as i32;
        let layout = card_layout(dpi, work_h, title.h.ceil() as i32, detail.h.ceil() as i32, hint_h);
        Ok(Self { dpi, layout, title, detail, hints, buttons: [button("Vazgeç")?, button("İzin ver")?] })
    }

    pub(crate) fn draw(&self, p: &Pen, t: &Theme, v: &View) {
        let (l, d) = (&self.layout, self.dpi);
        p.fill(Rect { x: 0, y: 0, w: l.w, h: l.h }, 0.0, t.bg, 1.0);
        p.text(&self.title, l.title.x as f32, l.title.y as f32, t.text);
        p.fill(l.frame, pxf(8.0, d), t.fill, 1.0);
        p.clip(l.text, || p.text(&self.detail, l.text.x as f32, (l.text.y - v.scroll) as f32, t.text));
        if l.max_scroll > 0 {
            let (top, h) = thumb(l.text.h, l.max_scroll, v.scroll, px(24, d));
            let x = l.frame.x + l.frame.w - px(9, d);
            p.fill(Rect { x, y: l.text.y + top, w: px(4, d), h }, pxf(2.0, d), t.dim, 0.8);
        }
        let hint = &self.hints[usize::from(!v.read)];
        p.text(hint, l.hint.x as f32, l.hint.y as f32, if v.read { t.dim } else { t.warn });

        let radius = pxf(8.0, d);
        let button = |r: Rect, which: Choice, text: &Text| {
            let hot = v.hover == Some(which);
            let (back, front) = match which {
                Choice::Deny => (if hot { t.hover } else { t.fill }, t.text),
                Choice::Allow if !v.read => (t.fill, t.dim),
                Choice::Allow => (t.accent, t.on_accent),
            };
            p.fill(r, radius, back, if which == Choice::Allow && hot && v.read { 0.88 } else { 1.0 });
            if which == Choice::Deny {
                p.stroke(r, radius, t.line, pxf(1.0, d));
            }
            if v.focus == which {
                let edge = if v.active { pxf(2.0, d) } else { pxf(1.0, d) };
                p.stroke(grow(r, px(3, d)), radius + pxf(3.0, d), if v.active { t.text } else { t.dim }, edge);
            }
            p.text_center(text, r, front);
        };
        button(l.deny, Choice::Deny, &self.buttons[0]);
        button(l.allow, Choice::Allow, &self.buttons[1]);
    }
}
#[derive(Debug, Clone, Copy)]
pub(crate) struct View {
    pub scroll: i32,
    pub read: bool,
    pub hover: Option<Choice>,
    pub focus: Choice,
    pub active: bool,
}

pub(crate) struct Card {
    pub hwnd: HWND,
    pub id: u64,
    face: Face,
    needs_click: bool,
    reply: SyncSender<bool>,
    view: Cell<View>,
    painted: Cell<bool>,
    shown_at: Cell<Option<Instant>>,
    /// Basilan dugme ve "Izin ver" ise onaylanan fiziksel basisin sirasi.
    pressed: Cell<Option<(Choice, Option<u64>)>>,
    pointer: Pointer,
    prev: Cell<Option<HWND>>,
}

impl Card {
    pub(crate) fn open(app: &App, id: u64, req: &ConfirmRequest, reply: SyncSender<bool>) {
        if let Err(e) = Self::try_open(app, id, req, reply) {
            app.finish_card(false);
            app.say(&format!("Onay penceresi açılamadı: {e}"));
        }
    }
    fn try_open(app: &App, id: u64, req: &ConfirmRequest, reply: SyncSender<bool>) -> Result<()> {
        let all = screens();
        let bar = app.bar.get().filter(|b| b.visible.get()).map(|b| b.rect());
        let (cx, cy) = bar.map_or_else(cursor, |r| r.center());
        let ada = app.ada_pencere.get().filter(|_| app.ada.get() && bar.is_none()).and_then(|a| a.konum());
        let s = ada.map(|a| a.0).or_else(|| screen_at(&all, cx, cy)).ok_or_else(|| ortak::Error::Os("ekran yok".into()))?;
        let face = Face::new(&app.gfx, req, app.hotkey.borrow().as_deref(), s.dpi, s.work.h)?;
        let (w, h) = (face.layout.w, face.layout.h);
        let top = bar.map_or(s.work.y + px(14, s.dpi), |r| r.y + r.h + px(8, s.dpi));
        let center = bar.map_or(s.work.x + s.work.w / 2, |r| r.center().0);
        let (mut x, mut y) = clamp_into(center - w / 2, top, w, h, s.work);
        // Adada soru, adanin yerinde acilir.
        if let Some(a) = app.ada_pencere.get().filter(|_| app.ada.get() && bar.is_none()) {
            if let Some((_, ax, ay)) = a.altinda(w, h) {
                (x, y) = (ax, ay);
            }
        }
        if app.cfg.offscreen {
            (x, y) = (-20_000, -20_000);
        }
        let ex = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        let hwnd = create(CLASS, ex, WS_POPUP, Rect { x, y, w, h }, HWND::default())?;
        exclude(hwnd);
        round(hwnd, &app.tema(), w, h, px(8, s.dpi));
        let read = face.layout.max_scroll == 0;
        let card = Rc::new(Card {
            hwnd,
            id,
            face,
            needs_click: req.needs_click,
            reply,
            view: Cell::new(View { scroll: 0, read, hover: None, focus: Choice::Deny, active: false }),
            painted: Cell::new(false),
            shown_at: Cell::new(None),
            pressed: Cell::new(None),
            pointer: Pointer::default(),
            prev: Cell::new(None),
        });
        *app.card.borrow_mut() = Some(card.clone());
        unsafe {
            let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW;
            SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, flags).map_err(|e| crate::os_err("SetWindowPos", e))?;
        }
        paint_now(app, hwnd);
        if !card.painted.get() {
            return Err(ortak::Error::Os("kart çizilemedi".into()));
        }
        // Dugme duran imlecin altinda belirdiyse kullanici once fareyi oynatmali.
        let (cx, cy) = cursor();
        card.pointer.start(to_screen(hwnd, card.face.layout.allow).contains(cx, cy));
        // Bekleme, icerik gercekten cizildikten sonra baslar.
        card.shown_at.set(Some(Instant::now()));
        Ok(())
    }

    /// Yalniz `App::finish_card` cagirir (kart listeden cikarildiktan sonra).
    pub(crate) fn finish(&self, yes: bool) {
        let _ = self.reply.try_send(yes);
        give_back(self.hwnd, self.prev.get());
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
    /// Kisayolla klavye erisimi; kart kendiliginden asla odak almaz.
    pub(crate) fn focus(&self) {
        self.prev.set(other_foreground().or(self.prev.get()));
        unsafe {
            let _ = SetForegroundWindow(self.hwnd);
            let _ = SetFocus(self.hwnd);
        }
    }

    fn change(&self, f: impl FnOnce(&mut View)) {
        let mut v = self.view.get();
        f(&mut v);
        self.view.set(v);
        redraw(self.hwnd);
    }
    fn scroll(&self, by: i32) {
        let max = self.face.layout.max_scroll;
        self.change(|v| {
            v.scroll = v.scroll.saturating_add(by).clamp(0, max);
            v.read |= v.scroll >= max;
        });
    }
    fn hit(&self, x: i32, y: i32) -> Option<Choice> {
        let l = &self.face.layout;
        if l.allow.contains(x, y) {
            Some(Choice::Allow)
        } else {
            l.deny.contains(x, y).then_some(Choice::Deny)
        }
    }
    fn gate(&self) -> Option<Gate> {
        Some(Gate {
            hwnd: self.hwnd.0 as isize,
            shown_at: self.shown_at.get()?,
            allow: to_screen(self.hwnd, self.face.layout.allow),
            needs_click: self.needs_click,
            read: self.view.get().read,
        })
    }
    fn settled(&self) -> bool {
        self.shown_at.get().is_some_and(|t| t.elapsed() >= SETTLE)
    }
    fn visible(&self) -> bool {
        unsafe { IsWindowVisible(self.hwnd) }.as_bool()
    }

    fn down(&self, app: &App, x: i32, y: i32) {
        let Some(which) = self.hit(x, y) else { return };
        let seq = match which {
            Choice::Deny if !self.settled() || origin() == Origin::Injected => return,
            Choice::Deny => None,
            Choice::Allow => {
                let Some(gate) = self.gate() else { return };
                match judge(&gate, &click_attempt(self.hwnd, x, y, self.pointer.by_agent()), app.physical.last()) {
                    Ok(seq) => Some(seq),
                    Err(why) => {
                        explain(app, why);
                        return;
                    }
                }
            }
        };
        self.pressed.set(Some((which, seq)));
        unsafe { SetCapture(self.hwnd) };
    }
    fn up(&self, app: &App, x: i32, y: i32) {
        let pressed = self.pressed.take();
        unsafe {
            let _ = ReleaseCapture();
        }
        let Some((which, seq)) = pressed else { return };
        if origin() == Origin::Injected || self.hit(x, y) != Some(which) {
            return;
        }
        match which {
            Choice::Deny => app.finish_card(false),
            // Basma ile birakma arasinda baska fiziksel basis ya da ortme olmamali.
            Choice::Allow => {
                let Via::Click { under, .. } = click_attempt(self.hwnd, x, y, false).via else { return };
                let unchanged = seq.is_some() && app.physical.last().map(|p| p.seq) == seq;
                // Dugme hala basiliyken gelen "birakildi" iletisi gercek degildir.
                let unchanged = unchanged && !fare_basili();
                if unchanged && under == self.hwnd.0 as isize && self.visible() {
                    app.finish_card(true);
                }
            }
        }
    }
    fn key(&self, app: &App, vk: VIRTUAL_KEY, repeat: bool) -> bool {
        let kind = match vk {
            VK_RETURN => PhysicalKind::Enter,
            VK_SPACE => PhysicalKind::Space,
            _ => PhysicalKind::Other,
        };
        let line = px(40, self.face.dpi);
        let page = self.face.layout.text.h * 9 / 10;
        // Gercek tus yalniz odaktaki karta gelir; degilse baska programin postasidir.
        if origin() == Origin::Injected || !same(unsafe { GetForegroundWindow() }, self.hwnd) {
            return true;
        }
        match vk {
            VK_TAB | VK_LEFT | VK_RIGHT => self.change(|v| {
                v.focus = if v.focus == Choice::Deny { Choice::Allow } else { Choice::Deny };
            }),
            VK_DOWN => self.scroll(line),
            VK_UP => self.scroll(-line),
            VK_NEXT => self.scroll(page),
            VK_PRIOR => self.scroll(-page),
            VK_END => self.scroll(i32::MAX),
            VK_HOME => self.scroll(i32::MIN),
            _ if repeat => return kind != PhysicalKind::Other,
            VK_ESCAPE if self.settled() => app.finish_card(false),
            VK_RETURN | VK_SPACE => match self.view.get().focus {
                Choice::Deny if self.settled() => app.finish_card(false),
                Choice::Deny => {}
                Choice::Allow => {
                    let Some(gate) = self.gate() else { return true };
                    let via = Via::Key { key: kind, on_allow: true };
                    match judge(&gate, &attempt(self.hwnd, via), app.physical.last()) {
                        Ok(_) if self.visible() => app.finish_card(true),
                        Ok(_) => {}
                        Err(why) => explain(app, why),
                    }
                }
            },
            _ => return false,
        }
        true
    }

    fn message(&self, app: &App, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<isize> {
        let (x, y) = point(lp);
        match msg {
            WM_PAINT => {
                let (t, v) = (app.tema(), self.view.get());
                if paint_window(app, self.hwnd, |p| self.face.draw(p, &t, &v)) {
                    self.painted.set(true);
                } else if self.shown_at.get().is_some() {
                    app.finish_card(false);
                }
            }
            WM_ERASEBKGND => return Some(1),
            // Dugmeler odak almadan calisir; govdeye tiklamak klavye icin odaklar.
            WM_MOUSEACTIVATE => {
                let (cx, cy) = cursor();
                let o = to_screen(self.hwnd, Rect::default());
                if self.hit(cx - o.x, cy - o.y).is_some() {
                    return Some(MA_NOACTIVATE as isize);
                }
                self.prev.set(other_foreground().or(self.prev.get()));
                return Some(MA_ACTIVATE as isize);
            }
            WM_ACTIVATE => {
                let active = wp.0 & 0xFFFF != 0;
                self.change(|v| {
                    v.active = active;
                    if !active {
                        v.focus = Choice::Deny;
                    }
                });
                return None;
            }
            WM_MOUSEMOVE => {
                self.pointer.moved();
                let hover = self.hit(x, y);
                if hover != self.view.get().hover {
                    track_leave(self.hwnd);
                    self.change(|v| v.hover = hover);
                }
            }
            WM_MOUSELEAVE => self.change(|v| v.hover = None),
            WM_LBUTTONDOWN => self.down(app, x, y),
            WM_LBUTTONUP => self.up(app, x, y),
            WM_CAPTURECHANGED => self.pressed.set(None),
            WM_MOUSEWHEEL => {
                let notch = i32::from((wp.0 >> 16) as i16);
                self.scroll(-notch * px(60, self.face.dpi) / 120);
            }
            WM_KEYDOWN => {
                if !self.key(app, VIRTUAL_KEY(wp.0 as u16), lp.0 >> 30 & 1 == 1) {
                    return None;
                }
            }
            WM_DPICHANGED if (wp.0 & 0xFFFF) as u32 != self.face.dpi => app.finish_card(false),
            WM_CLOSE => app.finish_card(false),
            // Pencere disaridan yok edildi: cevap hayir.
            WM_NCDESTROY => {
                let card = app.card.borrow_mut().take_if(|c| same(c.hwnd, self.hwnd));
                drop(card);
                return None;
            }
            _ => return None,
        }
        Some(0)
    }
}

fn explain(app: &App, why: Refusal) {
    match why {
        Refusal::Injected | Refusal::NoPhysical | Refusal::MovedByAgent => {
            app.say("İzin yalnız senin gerçek tıklamanla verilir.")
        }
        Refusal::NeedsClick => app.say("Bu izin yalnız fareyle verilir."),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Baska program karta tus postalayip odagi "Izin ver"e tasiyamaz, metni okunmus sayamaz.
    #[test]
    fn odaksiz_karta_postalanan_tus_islenmez() {
        let _tek = crate::canli::KART.lock().unwrap_or_else(|e| e.into_inner());
        let app = crate::canli::local_app();
        let detail = (0..200).map(|i| format!("satır {i}\n")).collect();
        let req = ConfirmRequest { title: "Silinsin mi?".into(), detail, needs_click: false, siradan: false };
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        Card::open(&app, 1, &req, tx);
        let kart = app.card.borrow().clone().unwrap();
        for vk in [VK_TAB, VK_END, VK_RETURN, VK_SPACE] {
            unsafe { SendMessageW(kart.hwnd, WM_KEYDOWN, WPARAM(vk.0.into()), LPARAM(0)) };
        }
        let v = kart.view.get();
        assert!(v.focus == Choice::Deny && !v.read && v.scroll == 0);
        assert!(rx.try_recv().is_err(), "kart acik kalir");
        app.finish_card(false);
        assert!(!rx.recv().unwrap());
    }
}

pub(crate) unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    guarded(hwnd, msg, wp, lp, |a| {
        let card = a.card.borrow().as_ref().filter(|c| same(c.hwnd, hwnd)).cloned();
        card.and_then(|c| c.message(a, msg, wp, lp))
    })
}
