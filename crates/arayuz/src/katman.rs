//! Tiklamalari geciren gosterim: hedef gostergesi, numaralar ve sekiller.
use crate::cizim::*;
use crate::metin::one_line;
use crate::yerlesim::*;
use crate::{Mark, Shape, Tone};
use ortak::{Rect, Result};
use std::time::Instant;
use windows::core::PCWSTR;
use windows::Win32::Foundation::HWND;

const MAX_SHAPES: usize = 200;
/// Modelden gelen koordinatlarla yapilan toplamalar tasmasin.
const FAR: i32 = 100_000;
/// Adim aninda bitse de gosterim en az bu kadar durur.
const STEP_MIN_MS: f32 = 350.0;
/// Adim bitince imlec, sonraki adim oradan baslasin diye bu kadar daha yerinde kalir.
const PARK_MS: f32 = 6_000.0;
const WAVE_MS: f32 = 420.0;
/// Arayuzun gokyuzu, civit ve mor tonlari.
const SKY: [Color; 3] = [0x5CCBFA, 0x6D8BF8, 0xB77CFB];
/// Kaldirma hic gelmezse.
const STEP_MAX_MS: f32 = 30_000.0;

pub(crate) struct Overlay {
    canvas: Layer,
    ring: Layer,
    arrow: Layer,
    tag: Layer,
    halo: Layer,
    halo_on: bool,
    badges: Vec<Badge>,
    shapes: Vec<Shape>,
    anim: Option<Anim>,
    last: Option<(i32, i32)>,
}
struct Anim {
    from: (i32, i32),
    to: (i32, i32),
    start: Instant,
    travel: u32,
    /// Cercevenin ekrandaki yeri.
    ring_at: (i32, i32),
    /// Etiketin imlec ucuna uzakligi.
    tag: (i32, i32),
    /// Yeri olmayan adimda imlec yoktur, yalniz etiket.
    pointer: bool,
    dpi: u32,
    click: bool,
    /// Imlec yoktan geldi: yavasca belirir.
    fresh: bool,
    /// Kaldirilana dek kalir.
    hold: bool,
    /// Kaldirildigi an (baslangictan ms).
    released: Option<f32>,
    /// Son cizilen kare; duran gosterim yeniden cizilmez.
    drawn: Option<(Face, f32)>,
}
/// Imlecin bir karedeki gorunusu.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Face {
    x: f32,
    y: f32,
    tilt: f32,
    /// 1: basili.
    press: f32,
    /// Basma dalgasi: 0 yok, 1 bitti.
    wave: f32,
    glow: f32,
    alpha: f32,
}
impl Face {
    #[cfg(test)]
    const REST: Face = Face { x: 0.0, y: 0.0, tilt: 0.0, press: 0.0, wave: 0.0, glow: 0.8, alpha: 1.0 };
}
fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
impl Anim {
    fn new() -> Self {
        Anim {
            from: (0, 0),
            to: (0, 0),
            start: Instant::now(),
            travel: 0,
            ring_at: (0, 0),
            tag: (0, 0),
            pointer: true,
            dpi: 96,
            click: false,
            fresh: false,
            hold: true,
            released: None,
            drawn: None,
        }
    }
    /// Imlecin gorunusu, etiketin saydamligi ve bitti mi.
    fn frame(&self) -> (Face, f32, bool) {
        self.at(self.start.elapsed().as_secs_f32() * 1000.0)
    }
    fn at(&self, t: f32) -> (Face, f32, bool) {
        let at = |t| pointer_frame(self.from, self.to, self.travel, t);
        let travel = self.travel as f32;
        let (f, tag) = if !self.hold {
            let f = at(t);
            (f, f.alpha)
        } else {
            let tag = at(step_time(t, travel, self.released));
            let f = if self.pointer { at(step_time(t, travel, parked(self.released, travel))) } else { tag };
            (f, tag.alpha)
        };
        let since = t - travel;
        let click = |x: f32| if self.click { x } else { 0.0 };
        let face = Face {
            x: f.x,
            y: f.y,
            tilt: f.tilt,
            press: click(smooth((since + 60.0) / 60.0) * (1.0 - smooth((since - 50.0) / 170.0))),
            wave: click((since / WAVE_MS).clamp(0.0, 1.0)),
            // Yavas nefes; 64 basamak, gereksiz yere cizilmesin.
            glow: ((0.8 + 0.2 * (t / 480.0).sin()) * 64.0).round() / 64.0,
            alpha: f.alpha * if self.fresh { smooth(t / 160.0) } else { 1.0 },
        };
        (face, tag * smooth(t / 140.0), f.done)
    }
}

/// Etiket soner, imlec bir sure daha bekler.
fn parked(released: Option<f32>, travel: f32) -> Option<f32> {
    released.map(|r| r.max(travel + STEP_MIN_MS) + PARK_MS)
}

/// Suren adimin `pointer_frame`e verilecek zamani: kaldirilana dek hedefte bekler, sonra soner.
fn step_time(t: f32, travel: f32, released: Option<f32>) -> f32 {
    let end = released.unwrap_or(STEP_MAX_MS).max(travel + STEP_MIN_MS);
    if t < end { t.min(travel) } else { travel + HOLD_MS + (t - end) }
}

/// (zemin, yazi)
pub(crate) fn tone(t: Tone) -> (Color, Color) {
    match t {
        Tone::Accent => (0x2F6FEB, 0xFFFFFF),
        Tone::Ok => (0x15803D, 0xFFFFFF),
        Tone::Warn => (0xF5B13D, 0x1A1200),
        Tone::Stop => (0xD13438, 0xFFFFFF),
    }
}

fn safe(v: i32) -> i32 {
    v.clamp(-FAR, FAR)
}
fn safe_rect(r: Rect) -> Rect {
    let (x, y) = (safe(r.x), safe(r.y));
    Rect { x, y, w: r.w.clamp(0, FAR), h: r.h.clamp(0, FAR) }
}
pub(crate) fn sanitize(s: Shape) -> Shape {
    match s {
        Shape::Box { rect, tone } => Shape::Box { rect: safe_rect(rect), tone },
        Shape::Circle { x, y, r, tone } => Shape::Circle { x: safe(x), y: safe(y), r: r.clamp(1, FAR / 10), tone },
        Shape::Arrow { from, to, tone } => {
            let f = |(x, y)| (safe(x), safe(y));
            Shape::Arrow { from: f(from), to: f(to), tone }
        }
        Shape::Label { x, y, text, tone } => Shape::Label { x: safe(x), y: safe(y), text: one_line(&text, 80), tone },
    }
}

fn desktop(screens: &[Screen]) -> Rect {
    screens.iter().fold(Rect::default(), |a, s| union(a, s.area))
}
fn shift(r: Rect, o: Rect) -> Rect {
    Rect { x: r.x - o.x, y: r.y - o.y, ..r }
}

/// Cizilecek parca ve kapladigi yer.
enum Piece {
    Badge(Badge, Text),
    Box(Rect, Tone, u32),
    Circle((i32, i32), i32, Tone, u32),
    Arrow((i32, i32), (i32, i32), Tone, u32),
    Label(Rect, Text, Tone, u32),
}
impl Piece {
    fn bounds(&self) -> Rect {
        match self {
            Piece::Badge(b, _) => grow(b.rect, 2),
            Piece::Box(r, _, dpi) => grow(*r, px(4, *dpi)),
            Piece::Circle((x, y), r, _, dpi) => grow(Rect { x: *x, y: *y, w: 1, h: 1 }, r + px(4, *dpi)),
            Piece::Arrow(a, b, _, dpi) => {
                let p = |(x, y): (i32, i32)| Rect { x, y, w: 1, h: 1 };
                grow(union(p(*a), p(*b)), px(12, *dpi))
            }
            Piece::Label(r, ..) => grow(*r, 2),
        }
    }
    /// `o`: tuvalin ekrandaki yeri. Beyaz dis cizgi her zeminde okunurluk icin.
    fn draw(&self, p: &Pen, o: Rect) {
        let f = |(x, y): (i32, i32)| ((x - o.x) as f32, (y - o.y) as f32);
        let w = |dpi| pxf(3.0, dpi);
        match self {
            Piece::Badge(b, t) => {
                let (back, front) = tone(Tone::Accent);
                let r = shift(b.rect, o);
                p.fill(grow(r, 1), pxf(7.0, b.dpi), 0xFFFFFF, 0.95);
                p.fill(r, pxf(6.0, b.dpi), back, 1.0);
                p.text_center(t, r, front);
            }
            Piece::Box(r, t, dpi) => {
                let r = shift(grow(*r, px(3, *dpi)), o);
                p.stroke(grow(r, 1), pxf(7.0, *dpi), 0xFFFFFF, w(*dpi) + 2.0);
                p.stroke(r, pxf(6.0, *dpi), tone(*t).0, w(*dpi));
            }
            Piece::Circle(c, r, t, dpi) => {
                p.ring(f(*c), *r as f32, 0xFFFFFF, w(*dpi) + 2.0);
                p.ring(f(*c), *r as f32, tone(*t).0, w(*dpi));
            }
            Piece::Arrow(a, b, t, dpi) => {
                let (a, b, c, size) = (f(*a), f(*b), tone(*t).0, pxf(14.0, *dpi));
                let head = arrow_head(a, b, size);
                let neck = ((head[1].0 + head[2].0) / 2.0, (head[1].1 + head[2].1) / 2.0);
                p.line(a, neck, 0xFFFFFF, w(*dpi) + 2.0);
                p.poly(&head, c, Some((0xFFFFFF, 3.0)));
                p.line(a, neck, c, w(*dpi));
            }
            Piece::Label(r, text, t, dpi) => {
                let (back, front) = tone(*t);
                let r = shift(*r, o);
                p.fill(grow(r, 1), pxf(7.0, *dpi), 0xFFFFFF, 0.95);
                p.fill(r, pxf(6.0, *dpi), back, 1.0);
                p.text_center(text, r, front);
            }
        }
    }
}

fn pill(g: &Gfx, text: &str, dpi: u32) -> Result<(Text, i32, i32)> {
    let t = g.text(text, bold(12.5), dpi, pxf(320.0, dpi), true)?;
    let (w, h) = (t.w.ceil() as i32 + px(16, dpi), t.h.ceil() as i32 + px(8, dpi));
    Ok((t, w, h))
}

fn pieces(g: &Gfx, badges: &[Badge], shapes: &[Shape], screens: &[Screen]) -> Result<Vec<Piece>> {
    let dpi = |x, y| screen_at(screens, x, y).map_or(96, |s| s.dpi);
    let mut out = Vec::new();
    for s in shapes {
        out.push(match s {
            Shape::Box { rect, tone } => {
                let (x, y) = rect.center();
                Piece::Box(*rect, *tone, dpi(x, y))
            }
            Shape::Circle { x, y, r, tone } => Piece::Circle((*x, *y), *r, *tone, dpi(*x, *y)),
            Shape::Arrow { from, to, tone } => Piece::Arrow(*from, *to, *tone, dpi(to.0, to.1)),
            Shape::Label { x, y, text, tone } => {
                let d = dpi(*x, *y);
                let (t, w, h) = pill(g, text, d)?;
                let area = screen_at(screens, *x, *y).map_or(Rect { x: *x, y: *y, w, h }, |s| s.area);
                let (x, y) = clamp_into(*x, *y, w, h, area);
                Piece::Label(Rect { x, y, w, h }, t, *tone, d)
            }
        });
    }
    for b in badges {
        let t = g.text(&b.no.to_string(), bold(11.5), b.dpi, b.rect.w as f32, true)?;
        out.push(Piece::Badge(*b, t));
    }
    Ok(out)
}

/// Parcalari kapsayan en kucuk goruntu ve ekrandaki yeri.
pub(crate) fn render(g: &Gfx, b: &[Badge], s: &[Shape], screens: &[Screen]) -> Result<Option<(Dib, Rect)>> {
    let list = pieces(g, b, s, screens)?;
    let all = list.iter().fold(Rect::default(), |a, p| union(a, p.bounds()));
    let area = intersect(all, desktop(screens));
    if area.is_empty() {
        return Ok(None);
    }
    let dib = Dib::new(area.w, area.h)?;
    g.paint(dib.dc, area.w, area.h, |p| list.iter().for_each(|x| x.draw(p, area)))?;
    Ok(Some((dib, area)))
}

/// Etiketin imlec ucuna gore yeri; ekrandan tasacaksa obur yana gecer.
fn tag_offset(to: (i32, i32), (w, h): (i32, i32), s: &Screen) -> (i32, i32) {
    let p = |v| px(v, s.dpi);
    let x = if to.0 + p(12) + w > s.area.x + s.area.w { -w - p(2) } else { p(12) };
    let y = if to.1 + p(29) + h > s.area.y + s.area.h { -h - p(4) } else { p(29) };
    (x, y)
}

/// Imlec goruntusunun kenari ve ucun icindeki yeri (96 DPI).
const FACE: i32 = 84;
const TIP: i32 = 32;

/// Koseleri yumusak ok, arkasinda arayuzun isigi. Ucun yeri kesirli olabilir: yavas hareket titremez.
pub(crate) fn pointer_image(g: &Gfx, f: &Face, dpi: u32) -> Result<Dib> {
    let u = pxf(1.0, dpi);
    let side = px(FACE, dpi);
    let dib = Dib::new(side, side)?;
    let tip = (px(TIP, dpi) as f32 + f.x.fract(), px(TIP, dpi) as f32 + f.y.fract());
    let h = 27.0 * u * (1.0 - 0.13 * f.press);
    let (sin, cos) = f.tilt.sin_cos();
    let at = |(a, b): (f32, f32)| (tip.0 + (a * cos - b * sin) * h, tip.1 + (a * sin + b * cos) * h);
    g.paint(dib.dc, side, side, |p| {
        p.glow(at((0.30, 0.30)), 26.0 * u, SKY[0], 0.40 * f.glow);
        p.glow(at((0.62, 0.62)), 22.0 * u, SKY[2], 0.34 * f.glow);
        if f.wave > 0.0 && f.wave < 1.0 {
            let e = 1.0 - (1.0 - f.wave).powi(3);
            p.glow(tip, (8.0 + 20.0 * e) * u, SKY[1], 0.34 * (1.0 - f.wave));
            p.ripple(tip, (5.0 + 23.0 * e) * u, SKY[1], 0.5 * (1.0 - f.wave), 3.0 * u);
            p.ripple(tip, (5.0 + 23.0 * e) * u, 0xFFFFFF, 0.75 * (1.0 - f.wave), 1.6 * u);
        }
        let body = [((0.0, 0.0), 0.10), ((0.98, 0.37), 0.17), ((0.47, 0.47), 0.10), ((0.37, 0.98), 0.17)];
        p.soft_poly(&body.map(|(q, r)| (at(q), r * h)), (at((0.05, 0.05)), at((0.72, 0.72))), SKY, u);
    })?;
    Ok(dib)
}

/// Cubukla ayni cam gorunumunde yuvarlak etiket.
fn tag_image(g: &Gfx, label: &str, s: &Screen, th: &Theme) -> Result<Dib> {
    let p = |v| px(v, s.dpi);
    let u = pxf(1.0, s.dpi);
    let t = g.text(&one_line(label, 60), bold(12.0), s.dpi, pxf(320.0, s.dpi), true)?;
    let (w, h, m) = (t.w.ceil() as i32 + p(32), t.h.ceil() as i32 + p(10), p(TAG_EDGE));
    let dib = Dib::new(w + 2 * m, h + 2 * m)?;
    let r = Rect { x: m, y: m, w, h };
    let round = |r: Rect| r.h as f32 / 2.0;
    g.paint(dib.dc, dib.w, dib.h, |pen| {
        for i in 1..=7 {
            let mut s = grow(r, i * m / 9);
            s.y += p(1);
            pen.fill(s, round(s), 0x0C1226, 0.026);
        }
        pen.fill(r, round(r), if th.dark { 0x3A4258 } else { 0xFFFFFF }, 1.0);
        let ic = grow(r, -1);
        pen.fill(ic, round(ic), if th.dark { 0x151A27 } else { 0xF7F9FE }, 1.0);
        let dot = (r.x as f32 + 13.0 * u, r.y as f32 + r.h as f32 / 2.0);
        pen.glow(dot, 8.0 * u, SKY[0], 0.55);
        pen.dot(dot, 3.0 * u, SKY[0], 1.0);
        pen.text(&t, (r.x + p(21)) as f32, (r.y as f32 + (r.h as f32 - t.h) / 2.0).round(), th.text);
    })?;
    Ok(dib)
}
const TAG_EDGE: i32 = 10;

/// Yeri olmayan adimin etiketi ve ekranin ust ortasindaki yeri.
fn banner_image(g: &Gfx, label: &str, s: &Screen, th: &Theme) -> Result<(Dib, (i32, i32))> {
    let dib = tag_image(g, label, s, th)?;
    let at = (s.work.x + (s.work.w - dib.w) / 2, s.work.y + px(28, s.dpi));
    Ok((dib, at))
}

impl Overlay {
    pub(crate) fn new(class: PCWSTR) -> Result<Self> {
        Ok(Self {
            canvas: Layer::new(class)?,
            ring: Layer::new(class)?,
            arrow: Layer::new(class)?,
            tag: Layer::new(class)?,
            halo: Layer::new(class)?,
            halo_on: false,
            badges: Vec::new(),
            shapes: Vec::new(),
            anim: None,
            last: None,
        })
    }
    pub(crate) fn excluded(&self) -> bool {
        self.canvas.excluded && self.ring.excluded && self.arrow.excluded && self.tag.excluded && self.halo.excluded
    }
    pub(crate) fn visible(&self) -> bool {
        self.canvas.shown() || self.anim.is_some()
    }
    pub(crate) fn moving(&self) -> bool {
        self.anim.is_some()
    }

    pub(crate) fn target(&mut self, g: &Gfx, m: Mark, label: &str, travel: u32, below: Option<HWND>) -> Result<()> {
        let all = screens();
        let old = self.anim.as_ref().filter(|a| a.pointer).map(|a| a.frame().0);
        if let Some(f) = old {
            // Yolda yeni hedef gelirse oldugu yerden doner.
            self.last = Some((f.x as i32, f.y as i32));
        }
        let hold = matches!(m, Mark::Step(_) | Mark::Click(_));
        let (to, area) = match m {
            Mark::Hide => {
                self.release_target();
                return Ok(());
            }
            Mark::Step(None) => {
                let Some(s) = all.first() else { return Ok(()) };
                let (dib, at) = banner_image(g, label, s, &theme())?;
                self.end_target();
                self.tag.set(dib);
                self.start(g, Anim { from: at, to: at, pointer: false, dpi: s.dpi, hold, ..Anim::new() }, below);
                return Ok(());
            }
            Mark::Rect(r) | Mark::Step(Some(r)) | Mark::Click(r) => {
                let r = safe_rect(r);
                // 1x1: yalniz nokta biliniyor.
                (r.center(), (r.w > 1 || r.h > 1).then_some(r))
            }
            Mark::Point(x, y) => ((safe(x), safe(y)), None),
        };
        let Some(s) = screen_at(&all, to.0, to.1) else { return Ok(()) };
        let from = self.last.unwrap_or_else(cursor);
        self.ring.hide();
        self.tag.hide();
        let mut ring_at = (0, 0);
        // Yapilan adimda cerceve yoktur; rehberde kullanici nereye basacagini gorsun.
        if !hold {
            let shape = match area {
                Some(rect) if !rect.is_empty() => Shape::Box { rect, tone: Tone::Accent },
                _ => Shape::Circle { x: to.0, y: to.1, r: px(18, s.dpi), tone: Tone::Accent },
            };
            if let Some((dib, at)) = render(g, &[], &[shape], &all)? {
                self.ring.set(dib);
                ring_at = (at.x, at.y);
            }
        }
        let mut tag = (0, 0);
        if !one_line(label, 60).is_empty() {
            let dib = tag_image(g, label, &s, &theme())?;
            tag = tag_offset(to, (dib.w, dib.h), &s);
            self.tag.set(dib);
        }
        self.last = Some(to);
        let click = matches!(m, Mark::Click(_));
        let a = Anim { from, to, travel, ring_at, tag, dpi: s.dpi, click, fresh: old.is_none(), hold, ..Anim::new() };
        self.start(g, a, below);
        Ok(())
    }
    fn start(&mut self, g: &Gfx, a: Anim, below: Option<HWND>) {
        self.anim = Some(a);
        self.tick(g, below);
    }
    /// Goruntuden dislanamiyorsa hemen kalkar, yoksa en az suresini doldurup soner.
    fn release_target(&mut self) {
        if !self.excluded() {
            self.end_target();
        } else if let Some(a) = self.anim.as_mut().filter(|a| a.hold && a.released.is_none()) {
            a.released = Some(a.start.elapsed().as_secs_f32() * 1000.0);
        }
    }

    /// Bir animasyon karesi.
    pub(crate) fn tick(&mut self, g: &Gfx, below: Option<HWND>) {
        let Some(a) = &mut self.anim else { return };
        let (f, tag, done) = a.frame();
        if done {
            self.end_target();
            return;
        }
        let old = a.drawn.replace((f, tag));
        if old == Some((f, tag)) {
            return;
        }
        // Uc eksi koordinatta da dogru pikselde: `fract` isaretlidir, `trunc` onunla toplanir.
        let (x, y) = (f.x.trunc() as i32, f.y.trunc() as i32);
        if a.pointer {
            if let Ok(dib) = pointer_image(g, &f, a.dpi) {
                self.arrow.set(dib);
                self.arrow.show(x - px(TIP, a.dpi), y - px(TIP, a.dpi), f.alpha, below);
            }
        }
        if !a.hold {
            self.ring.show(a.ring_at.0, a.ring_at.1, f.alpha, below);
        }
        if tag > 0.0 {
            let (rx, ry) = (f.x.round() as i32, f.y.round() as i32);
            self.tag.show(rx + a.tag.0, ry + a.tag.1, tag, below);
        } else if old.is_some_and(|o| o.1 > 0.0) {
            self.tag.hide();
        }
    }
    fn end_target(&mut self) {
        self.anim = None;
        self.ring.hide();
        self.arrow.hide();
        self.tag.hide();
    }

    pub(crate) fn numbers(&mut self, g: &Gfx, items: &[(u32, Rect)], below: Option<HWND>) -> Result<()> {
        let items: Vec<_> = items.iter().map(|(n, r)| (*n, safe_rect(*r))).collect();
        self.badges = badges(&items, &screens());
        self.refresh(g, below)
    }
    pub(crate) fn draw(&mut self, g: &Gfx, shapes: Vec<Shape>, below: Option<HWND>) -> Result<()> {
        self.shapes = shapes.into_iter().take(MAX_SHAPES).map(sanitize).collect();
        self.refresh(g, below)
    }
    fn refresh(&mut self, g: &Gfx, below: Option<HWND>) -> Result<()> {
        self.canvas.hide();
        if let Some((dib, at)) = render(g, &self.badges, &self.shapes, &screens())? {
            self.canvas.set(dib);
            self.canvas.show(at.x, at.y, 1.0, below);
        }
        Ok(())
    }
    /// Ajan aktif calisirken ekran kenarlarinda yumusak Skydive isik halesi gosterir.
    pub(crate) fn set_halo(&mut self, g: &Gfx, on: bool, below: Option<HWND>) {
        if self.halo_on == on {
            return;
        }
        self.halo_on = on;
        if !on {
            self.halo.hide();
            return;
        }
        let Some(s) = screens().into_iter().next() else { return };
        let r = s.area;
        let Ok(dib) = Dib::new(r.w, r.h) else { return };
        let ok = g.paint(dib.dc, r.w, r.h, |p| {
            let inset = |m: i32| Rect { x: m, y: m, w: (r.w - 2 * m).max(1), h: (r.h - 2 * m).max(1) };
            p.stroke(inset(px(3, s.dpi)), pxf(8.0, s.dpi), 0x38BDF8, pxf(6.0, s.dpi));
            p.stroke(inset(1), pxf(6.0, s.dpi), 0x7DD3FC, pxf(2.5, s.dpi));
        });
        if ok.is_ok() {
            self.halo.set(dib);
            self.halo.show(r.x, r.y, 0.55, below);
        }
    }

    pub(crate) fn clear(&mut self) {
        self.end_target();
        self.halo_on = false;
        self.halo.hide();
        self.badges.clear();
        self.shapes.clear();
        self.canvas.hide();
    }
}

/// Bir tiklamanin kareleri (goz denetimi): yol, basma ve bekleme.
#[cfg(test)]
pub(crate) fn film(g: &Gfx, label: &str, s: &Screen, th: &Theme) -> Vec<Dib> {
    use windows::Win32::Graphics::Gdi::*;
    let a = Anim { from: (60, 330), to: (560, 90), travel: glide_ms((60, 330), (560, 90)), click: true, fresh: true, dpi: s.dpi, ..Anim::new() };
    let tag = tag_image(g, label, s, th).unwrap();
    let off = tag_offset(a.to, (tag.w, tag.h), s);
    let mut out = vec![];
    for i in 0..60 {
        let (f, k, _) = a.at(i as f32 * 1000.0 / 60.0);
        let kare = Dib::new(860, 420).unwrap();
        g.paint(kare.dc, kare.w, kare.h, |p| p.fill(Rect { x: 0, y: 0, w: 860, h: 420 }, 0.0, if th.dark { 0x20242E } else { 0xE9EDF5 }, 1.0)).unwrap();
        let koy = |d: &Dib, x: i32, y: i32, al: f32| unsafe {
            let b = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: (al * 255.0) as u8, AlphaFormat: AC_SRC_ALPHA as u8 };
            let _ = GdiAlphaBlend(kare.dc, x, y, d.w, d.h, d.dc, 0, 0, d.w, d.h, b);
        };
        let ok = pointer_image(g, &f, s.dpi).unwrap();
        koy(&ok, f.x.trunc() as i32 - px(TIP, s.dpi), f.y.trunc() as i32 - px(TIP, s.dpi), f.alpha);
        koy(&tag, f.x.round() as i32 + off.0, f.y.round() as i32 + off.1, k);
        out.push(kare);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn model_koordinatlari_tasmaz() {
        let m = i32::MAX;
        let s = sanitize(Shape::Box { rect: Rect { x: m, y: i32::MIN, w: m, h: -5 }, tone: Tone::Ok });
        let Shape::Box { rect, .. } = s else { panic!() };
        assert_eq!(rect, Rect { x: FAR, y: -FAR, w: FAR, h: 0 });
        let Shape::Label { text, .. } = sanitize(Shape::Label { x: 0, y: 0, text: "a\u{202e}".into(), tone: Tone::Ok })
        else { panic!() };
        assert_eq!(text, "a⟨U+202E⟩");
    }
    #[test]
    fn suren_adim_kaldirilinca_soner() {
        let alpha = |t: f32, released| {
            let f = pointer_frame((0, 0), (10, 10), 120, step_time(t, 120.0, released));
            (f.alpha, f.done)
        };
        assert_eq!(alpha(20_000.0, None), (1.0, false), "uzun yazi boyunca kalir");
        assert_eq!(alpha(300.0, Some(5.0)), (1.0, false), "aninda biten adim da gorunur");
        assert!(alpha(120.0 + STEP_MIN_MS + FADE_MS / 2.0, Some(5.0)).0 < 0.6);
        assert!(alpha(120.0 + STEP_MIN_MS + FADE_MS, Some(5.0)).1);
        assert!(alpha(4000.0 + FADE_MS, Some(4000.0)).1);
        assert!(alpha(STEP_MAX_MS + FADE_MS, None).1, "kaldirma gelmezse de biter");
    }
    #[test]
    fn adim_bitince_etiket_soner_imlec_bekler() {
        let a = Anim { to: (100, 50), travel: 300, released: Some(5.0), click: true, ..Anim::new() };
        let son = 300.0 + STEP_MIN_MS + FADE_MS + 50.0;
        let (f, etiket, bitti) = a.at(son);
        assert_eq!((f.x, f.y, f.alpha, f.press, bitti, etiket), (100.0, 50.0, 1.0, 0.0, false, 0.0));
        assert!(a.at(son + PARK_MS).2, "is bitince imlec de gider");
        assert!(a.at(300.0).0.press > 0.9 && a.at(120.0).0.press == 0.0, "varinca basar");
        assert!(Anim { pointer: false, ..a }.at(son).2, "yeri olmayan adimda imlec yok");
    }
    #[test]
    fn imlec_ekrana_uyar() {
        let g = Gfx::new().unwrap();
        for dpi in [96, 144, 192] {
            let d = pointer_image(&g, &Face { press: 1.0, wave: 0.9, tilt: 0.2, ..Face::REST }, dpi).unwrap();
            let v = |x: i32, y: i32| d.pixels()[((y * d.w + x) * 4 + 3) as usize];
            assert!((0..d.w).all(|i| v(i, 0) < 8 && v(0, i) < 8 && v(i, d.h - 1) < 8 && v(d.w - 1, i) < 8), "kenardan tasmaz");
            assert_eq!(v(px(TIP + 6, dpi), px(TIP + 6, dpi)), 255);
        }
    }
    /// Gercek katmanlar ekranda birkac saniye gorunur; girdi gonderilmez.
    #[test]
    #[ignore = "ekranda gosterir"]
    fn imlec_adimdan_adima_gider() {
        use windows::Win32::UI::WindowsAndMessaging::{GetWindowRect, IsWindowVisible};
        let app = crate::canli::local_app();
        let mut o = app.overlay.borrow_mut();
        let gorunur = |l: &Layer| unsafe { IsWindowVisible(l.hwnd) }.as_bool();
        let uc = |o: &Overlay| {
            let mut r = Default::default();
            unsafe { GetWindowRect(o.arrow.hwnd, &mut r) }.unwrap();
            let t = px(TIP, o.anim.as_ref().unwrap().dpi);
            (r.left + t, r.top + t)
        };
        let oynat = |o: &mut Overlay, ms: u64| {
            let son = Instant::now() + std::time::Duration::from_millis(ms);
            while Instant::now() < son {
                o.tick(&app.gfx, None);
                std::thread::sleep(std::time::Duration::from_millis(8));
            }
        };
        let kare = |x, y| Mark::Click(Rect { x, y, w: 120, h: 40 });
        o.target(&app.gfx, kare(300, 300), "Tıklıyor: Kaydet", 120, None).unwrap();
        oynat(&mut o, 250);
        assert_eq!(uc(&o), (360, 320));
        assert!(gorunur(&o.arrow) && gorunur(&o.tag) && !gorunur(&o.ring), "imlec ve etiketi");
        o.target(&app.gfx, Mark::Hide, "", 120, None).unwrap();
        oynat(&mut o, 900);
        assert!(gorunur(&o.arrow) && !gorunur(&o.tag), "etiket gitti, imlec bekliyor");
        // Yeri olmayan adimdan sonra da son yerinden devam eder.
        o.target(&app.gfx, Mark::Step(None), "Açıyor: Hesap", 120, None).unwrap();
        assert!(!gorunur(&o.arrow) && gorunur(&o.tag));
        o.target(&app.gfx, kare(900, 500), "Yazıyor", 120, None).unwrap();
        assert_eq!(o.anim.as_ref().unwrap().from, (360, 320));
        oynat(&mut o, 250);
        assert_eq!(uc(&o), (960, 520));
        o.clear();
        assert!(!gorunur(&o.arrow) && !gorunur(&o.tag), "durdurunca hemen kalkar");
    }
    #[test]
    fn etiket_ekrandan_tasmaz() {
        let area = Rect { x: 0, y: 0, w: 800, h: 600 };
        let s = Screen { area, work: area, dpi: 96 };
        for to in [(5, 5), (795, 595), (795, 5), (5, 595)] {
            let (x, y) = tag_offset(to, (120, 24), &s);
            assert!(to.0 + x >= 0 && to.0 + x + 120 <= 800 && to.1 + y >= 0 && to.1 + y + 24 <= 600, "{to:?}");
        }
    }
    #[test]
    fn yersiz_adimin_etiketi_ekranda_kalir() {
        let g = Gfx::new().unwrap();
        let area = Rect { x: -1920, y: 100, w: 1920, h: 1080 };
        for dpi in [96, 192] {
            let s = Screen { area, work: area, dpi };
            let (dib, (x, y)) = banner_image(&g, &"Açıyor: çok uzun bir uygulama adı ".repeat(5), &s, &DARK).unwrap();
            assert!(x >= area.x && x + dib.w <= area.x + area.w && y > area.y, "{x},{y} {}", dib.w);
            assert!(dib.pixels().chunks(4).any(|p| p[3] == 255));
        }
    }
    #[test]
    fn tuval_masaustune_kirpilir_ve_cizer() {
        let g = Gfx::new().unwrap();
        let area = Rect { x: 0, y: 0, w: 400, h: 300 };
        let s = [Screen { area, work: area, dpi: 96 }];
        let shape = [Shape::Circle { x: 400, y: 150, r: 50, tone: Tone::Stop }];
        let (dib, at) = render(&g, &[], &shape, &s).unwrap().unwrap();
        assert!(at.x + at.w <= 400 && at.w >= 50, "{at:?}");
        assert!(dib.pixels().chunks(4).any(|p| p[2] > 180 && p[3] == 255), "kirmizi cizgi");
        assert!(dib.pixels().chunks(4).any(|p| p[3] == 0), "ici saydam");
        let away = [Shape::Circle { x: 5000, y: 0, r: 5, tone: Tone::Ok }];
        assert!(render(&g, &[], &away, &s).unwrap().is_none());
    }
}
