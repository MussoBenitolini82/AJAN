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

pub(crate) struct Overlay {
    canvas: Layer,
    ring: Layer,
    arrow: Layer,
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
    ring_at: (i32, i32),
    /// Goruntu icinde imlec ucunun yeri.
    tip: (i32, i32),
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

/// Imlec ve etiketi; (goruntu, ucun goruntudeki yeri).
pub(crate) fn pointer_image(g: &Gfx, to: (i32, i32), label: &str, s: &Screen) -> Result<(Dib, (i32, i32))> {
    let p = |v| px(v, s.dpi);
    let arrow = Rect { x: -p(3), y: -p(3), w: p(22), h: p(30) };
    let mut all = arrow;
    let mut tag = None;
    let label = one_line(label, 60);
    if !label.is_empty() {
        let (t, w, h) = pill(g, &label, s.dpi)?;
        let (mut x, mut y) = (p(16), p(24));
        if to.0 + x + w > s.area.x + s.area.w {
            x = -w - p(4);
        }
        if to.1 + y + h > s.area.y + s.area.h {
            y = -h - p(6);
        }
        let r = Rect { x, y, w, h };
        all = union(all, grow(r, 2));
        tag = Some((t, r));
    }
    let dib = Dib::new(all.w, all.h)?;
    let (back, front) = tone(Tone::Accent);
    g.paint(dib.dc, all.w, all.h, |pen| {
        if let Some((t, r)) = &tag {
            let r = shift(*r, all);
            pen.fill(grow(r, 1), pxf(9.0, s.dpi), 0xFFFFFF, 0.95);
            pen.fill(r, pxf(8.0, s.dpi), back, 1.0);
            pen.text_center(t, r, front);
        }
        let shape = pointer_shape(pxf(24.0, s.dpi), -all.x as f32, -all.y as f32);
        pen.poly(&shape, back, Some((0xFFFFFF, pxf(3.5, s.dpi))));
    })?;
    Ok((dib, (-all.x, -all.y)))
}

impl Overlay {
    pub(crate) fn new(class: PCWSTR) -> Result<Self> {
        Ok(Self {
            canvas: Layer::new(class)?,
            ring: Layer::new(class)?,
            arrow: Layer::new(class)?,
            halo: Layer::new(class)?,
            halo_on: false,
            badges: Vec::new(),
            shapes: Vec::new(),
            anim: None,
            last: None,
        })
    }
    pub(crate) fn excluded(&self) -> bool {
        self.canvas.excluded && self.ring.excluded && self.arrow.excluded && self.halo.excluded
    }
    pub(crate) fn visible(&self) -> bool {
        self.canvas.shown() || self.anim.is_some()
    }
    pub(crate) fn moving(&self) -> bool {
        self.anim.is_some()
    }

    pub(crate) fn target(&mut self, g: &Gfx, m: Mark, label: &str, travel: u32, below: Option<HWND>) -> Result<()> {
        let all = screens();
        let (to, area) = match m {
            Mark::Rect(r) => {
                let r = safe_rect(r);
                (r.center(), Some(r))
            }
            Mark::Point(x, y) => ((safe(x), safe(y)), None),
        };
        let Some(s) = screen_at(&all, to.0, to.1) else { return Ok(()) };
        let from = match &self.anim {
            Some(a) => {
                let f = pointer_frame(a.from, a.to, a.travel, a.start.elapsed().as_secs_f32() * 1000.0);
                (f.x as i32, f.y as i32)
            }
            None => self.last.unwrap_or_else(cursor),
        };
        let shape = match area {
            Some(rect) if !rect.is_empty() => Shape::Box { rect, tone: Tone::Accent },
            _ => Shape::Circle { x: to.0, y: to.1, r: px(18, s.dpi), tone: Tone::Accent },
        };
        self.ring.hide();
        let mut ring_at = (0, 0);
        if let Some((dib, at)) = render(g, &[], &[shape], &all)? {
            self.ring.set(dib);
            ring_at = (at.x, at.y);
        }
        let (dib, tip) = pointer_image(g, to, label, &s)?;
        self.arrow.set(dib);
        self.last = Some(to);
        self.anim = Some(Anim { from, to, start: Instant::now(), travel, ring_at, tip });
        self.tick(below);
        Ok(())
    }

    /// Bir animasyon karesi.
    pub(crate) fn tick(&mut self, below: Option<HWND>) {
        let Some(a) = &self.anim else { return };
        let f = pointer_frame(a.from, a.to, a.travel, a.start.elapsed().as_secs_f32() * 1000.0);
        if f.done {
            self.end_target();
            return;
        }
        self.ring.show(a.ring_at.0, a.ring_at.1, f.alpha, below);
        self.arrow.show(f.x.round() as i32 - a.tip.0, f.y.round() as i32 - a.tip.1, f.alpha, below);
    }
    fn end_target(&mut self) {
        self.anim = None;
        self.ring.hide();
        self.arrow.hide();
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
