//! Direct2D/DirectWrite ile yumusak kenarli cizim, DIB, katmanli pencere, tema ve ekran bilgisi.
//! Dib ve katmanli pencere DeskDive `desktop/win32/gdi.rs` + `overlay/win32.rs`ten uyarlandi (MIT).
use crate::yerlesim::{px, Screen};
use crate::{last_err, os_err};
use ortak::{Rect, Result};
use std::cell::RefCell;
use std::ffi::c_void;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::*;

pub(crate) type Color = u32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Theme {
    pub dark: bool,
    pub bg: Color,
    pub fill: Color,
    pub hover: Color,
    pub line: Color,
    pub text: Color,
    pub dim: Color,
    pub accent: Color,
    pub on_accent: Color,
    pub ok: Color,
    pub warn: Color,
    pub stop: Color,
}
pub(crate) const DARK: Theme = Theme {
    dark: true,
    bg: 0x131418,
    fill: 0x1B1D24,
    hover: 0x262934,
    line: 0x292C38,
    text: 0xF5F6FA,
    dim: 0x9398A6,
    accent: 0x6EA8FE,
    on_accent: 0x0E1117,
    ok: 0x34D399,
    warn: 0xFBBF24,
    stop: 0xF87171,
};
pub(crate) const LIGHT: Theme = Theme {
    dark: false,
    bg: 0xFFFFFF,
    fill: 0xF5F6F8,
    hover: 0xEAECEF,
    line: 0xE2E5EC,
    text: 0x14161A,
    dim: 0x636875,
    accent: 0x2563EB,
    on_accent: 0xFFFFFF,
    ok: 0x059669,
    warn: 0xD97706,
    stop: 0xDC2626,
};
/// Adanin siyahi.
pub(crate) const ADA: Theme = Theme { bg: 0x000000, fill: 0x16181F, hover: 0x242732, line: 0x2A2D38, accent: 0x38BDF8, ..DARK };
/// Cam ada: soru karti da ayni lacivert tonda.
pub(crate) const CAM: Theme = Theme { bg: 0x161D31, fill: 0x222B45, hover: 0x2E3957, line: 0x46527A, accent: 0x38BDF8, dim: 0xB4BACB, ..DARK };
pub(crate) fn theme() -> Theme {
    let (mut light, mut len) = (1u32, 4u32);
    let key = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
    let out = Some(&mut light as *mut u32 as *mut c_void);
    let r = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, key, w!("AppsUseLightTheme"), RRF_RT_REG_DWORD, None, out, Some(&mut len))
    };
    if r == ERROR_SUCCESS && light == 0 { DARK } else { LIGHT }
}

pub(crate) fn colorref(c: Color) -> COLORREF {
    COLORREF((c & 0xFF) << 16 | (c & 0xFF00) | (c >> 16))
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Font {
    /// 96 DPI'daki boy.
    pub size: f32,
    pub bold: bool,
    pub icon: bool,
}
pub(crate) const fn font(size: f32) -> Font {
    Font { size, bold: false, icon: false }
}
pub(crate) const fn bold(size: f32) -> Font {
    Font { size, bold: true, icon: false }
}
pub(crate) const fn icon(size: f32) -> Font {
    Font { size, bold: false, icon: true }
}

pub(crate) struct Text {
    layout: IDWriteTextLayout,
    pub w: f32,
    pub h: f32,
}

pub(crate) struct Gfx {
    d2d: ID2D1Factory,
    dw: IDWriteFactory,
    target: RefCell<Option<ID2D1DCRenderTarget>>,
}

impl Gfx {
    pub(crate) fn new() -> Result<Self> {
        unsafe {
            Ok(Self {
                d2d: D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).map_err(|e| os_err("Direct2D", e))?,
                dw: DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).map_err(|e| os_err("DirectWrite", e))?,
                target: RefCell::new(None),
            })
        }
    }

    /// `width` pikselde satir kirar. `one_line` ise sonu uc noktayla kesilir.
    pub(crate) fn text(&self, s: &str, f: Font, dpi: u32, width: f32, one_line: bool) -> Result<Text> {
        let make = || unsafe {
            let family = if f.icon { w!("Segoe MDL2 Assets") } else { w!("Segoe UI") };
            let weight = if f.bold { DWRITE_FONT_WEIGHT_SEMI_BOLD } else { DWRITE_FONT_WEIGHT_NORMAL };
            let size = f.size * dpi as f32 / 96.0;
            let (style, stretch) = (DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL);
            let format = self.dw.CreateTextFormat(family, None, weight, style, stretch, size, w!("tr-TR"))?;
            let units: Vec<u16> = s.encode_utf16().collect();
            let layout = self.dw.CreateTextLayout(&units, &format, width.max(1.0), 1.0e6)?;
            if one_line {
                layout.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                let cut = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() };
                layout.SetTrimming(&cut, &self.dw.CreateEllipsisTrimmingSign(&format)?)?;
            } else {
                layout.SetWordWrapping(DWRITE_WORD_WRAPPING_EMERGENCY_BREAK)?;
            }
            let mut m = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut m)?;
            Ok(Text { layout, w: m.width.min(width), h: m.height })
        };
        make().map_err(|e: windows::core::Error| os_err("metin", e))
    }

    fn target(&self) -> windows::core::Result<ID2D1DCRenderTarget> {
        if let Some(t) = &*self.target.borrow() {
            return Ok(t.clone());
        }
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            // Kucuk pencereler icin GPU baglami acmak hem yavas hem gereksiz.
            r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpiX: 96.0,
            dpiY: 96.0,
            usage: D2D1_RENDER_TARGET_USAGE_NONE,
            minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
        };
        let t = unsafe {
            let t = self.d2d.CreateDCRenderTarget(&props)?;
            t.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            t
        };
        *self.target.borrow_mut() = Some(t.clone());
        Ok(t)
    }

    pub(crate) fn paint(&self, dc: HDC, w: i32, h: i32, f: impl FnOnce(&Pen)) -> Result<()> {
        let run = || unsafe {
            let t = self.target()?;
            t.BindDC(dc, &RECT { left: 0, top: 0, right: w, bottom: h })?;
            t.BeginDraw();
            t.Clear(Some(&color(0, 0.0)));
            // Firca yoksa kart bos kalir; cizilmis sayilmasin.
            let ciz = t.CreateSolidColorBrush(&color(0, 1.0), None).map(|brush| f(&Pen { t: &t, brush, d2d: &self.d2d }));
            t.EndDraw(None, None).and(ciz)
        };
        run().map_err(|e| {
            // Hedef kaybolduysa bir sonraki cizim yenisini kurar.
            *self.target.borrow_mut() = None;
            os_err("cizim", e)
        })
    }
}

fn color(c: Color, a: f32) -> D2D1_COLOR_F {
    let f = |s: u32| ((c >> s) & 0xFF) as f32 / 255.0;
    D2D1_COLOR_F { r: f(16), g: f(8), b: f(0), a }
}
fn pt((x, y): (f32, f32)) -> D2D_POINT_2F {
    D2D_POINT_2F { x, y }
}
fn rectf(r: Rect, inset: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left: r.x as f32 + inset,
        top: r.y as f32 + inset,
        right: (r.x + r.w) as f32 - inset,
        bottom: (r.y + r.h) as f32 - inset,
    }
}

pub(crate) struct Pen<'a> {
    t: &'a ID2D1DCRenderTarget,
    brush: ID2D1SolidColorBrush,
    d2d: &'a ID2D1Factory,
}
impl Pen<'_> {
    fn ink(&self, c: Color, a: f32) -> &ID2D1SolidColorBrush {
        unsafe { self.brush.SetColor(&color(c, a)) };
        &self.brush
    }
    pub(crate) fn fill(&self, r: Rect, radius: f32, c: Color, a: f32) {
        let rr = D2D1_ROUNDED_RECT { rect: rectf(r, 0.0), radiusX: radius, radiusY: radius };
        unsafe { self.t.FillRoundedRectangle(&rr, self.ink(c, a)) };
    }
    /// Cizgi dikdortgenin icinde kalir.
    pub(crate) fn stroke(&self, r: Rect, radius: f32, c: Color, width: f32) {
        let rr = D2D1_ROUNDED_RECT { rect: rectf(r, width / 2.0), radiusX: radius, radiusY: radius };
        unsafe { self.t.DrawRoundedRectangle(&rr, self.ink(c, 1.0), width, None) };
    }
    pub(crate) fn dot(&self, center: (f32, f32), r: f32, c: Color, a: f32) {
        let e = D2D1_ELLIPSE { point: pt(center), radiusX: r, radiusY: r };
        unsafe { self.t.FillEllipse(&e, self.ink(c, a)) };
    }
    pub(crate) fn ring(&self, center: (f32, f32), r: f32, c: Color, width: f32) {
        let e = D2D1_ELLIPSE { point: pt(center), radiusX: r, radiusY: r };
        unsafe { self.t.DrawEllipse(&e, self.ink(c, 1.0), width, None) };
    }
    pub(crate) fn line(&self, a: (f32, f32), b: (f32, f32), c: Color, width: f32) {
        unsafe { self.t.DrawLine(pt(a), pt(b), self.ink(c, 1.0), width, None) };
    }
    /// Kapali cokgen; `edge` varsa kenar cizgisi.
    pub(crate) fn poly(&self, points: &[(f32, f32)], c: Color, edge: Option<(Color, f32)>) {
        let Some((first, rest)) = points.split_first() else { return };
        let run = || unsafe {
            let g = self.d2d.CreatePathGeometry()?;
            let sink = g.Open()?;
            sink.BeginFigure(pt(*first), D2D1_FIGURE_BEGIN_FILLED);
            sink.AddLines(&rest.iter().copied().map(pt).collect::<Vec<_>>());
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            sink.Close()?;
            if let Some((c, width)) = edge {
                self.t.DrawGeometry(&g, self.ink(c, 1.0), width, None);
            }
            self.t.FillGeometry(&g, self.ink(c, 1.0), None);
            windows::core::Result::Ok(())
        };
        let _ = run();
    }
    /// Kenari yuvarlak, dolu kapali bicim.
    pub(crate) fn yumusak(&self, points: &[(f32, f32)], kalin: f32, c: Color, a: f32) {
        let Some((first, rest)) = points.split_first() else { return };
        let run = || unsafe {
            let g = self.d2d.CreatePathGeometry()?;
            let sink = g.Open()?;
            sink.BeginFigure(pt(*first), D2D1_FIGURE_BEGIN_FILLED);
            sink.AddLines(&rest.iter().copied().map(pt).collect::<Vec<_>>());
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            sink.Close()?;
            let b = D2D1_STROKE_STYLE_PROPERTIES { lineJoin: D2D1_LINE_JOIN_ROUND, ..Default::default() };
            self.t.DrawGeometry(&g, self.ink(c, a), kalin, &self.d2d.CreateStrokeStyle(&b, None)?);
            self.t.FillGeometry(&g, self.ink(c, a), None);
            windows::core::Result::Ok(())
        };
        let _ = run();
    }
    fn stops(&self, stops: &[(f32, Color, f32)]) -> windows::core::Result<ID2D1GradientStopCollection> {
        let v: Vec<_> = stops.iter().map(|s| D2D1_GRADIENT_STOP { position: s.0, color: color(s.1, s.2) }).collect();
        unsafe { self.t.CreateGradientStopCollection(&v, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) }
    }
    /// Kenari belirsiz isik.
    pub(crate) fn glow(&self, center: (f32, f32), r: f32, c: Color, a: f32) {
        let run = || unsafe {
            let s = self.stops(&[(0.0, c, a), (0.35, c, a * 0.62), (0.7, c, a * 0.16), (1.0, c, 0.0)])?;
            let p = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES { center: pt(center), radiusX: r, radiusY: r, ..Default::default() };
            let b = self.t.CreateRadialGradientBrush(&p, None, &s)?;
            self.t.FillEllipse(&D2D1_ELLIPSE { point: pt(center), radiusX: r, radiusY: r }, &b);
            windows::core::Result::Ok(())
        };
        let _ = run();
    }
    /// Koseleri yumusatilmis cokgen (nokta, yaricap): yumusak golge, beyaz kenar ve `from`dan `to`ya gecisli dolgu.
    pub(crate) fn soft_poly(&self, v: &[((f32, f32), f32)], (from, to): ((f32, f32), (f32, f32)), colors: [Color; 3], unit: f32) {
        let n = v.len();
        let toward = |a: (f32, f32), b: (f32, f32), r: f32| {
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let k = r / dx.hypot(dy).max(0.001);
            pt((a.0 + dx * k, a.1 + dy * k))
        };
        let shape = |dy: f32| unsafe {
            let at = |i: usize| (v[i % n].0 .0, v[i % n].0 .1 + dy);
            let g = self.d2d.CreatePathGeometry()?;
            let sink = g.Open()?;
            sink.BeginFigure(toward(at(0), at(1), v[0].1), D2D1_FIGURE_BEGIN_FILLED);
            for i in 1..=n {
                let r = v[i % n].1;
                sink.AddLine(toward(at(i), at(i + n - 1), r));
                sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT { point1: pt(at(i)), point2: toward(at(i), at(i + 1), r) });
            }
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            sink.Close()?;
            windows::core::Result::Ok(g)
        };
        let run = || unsafe {
            let shade = shape(1.6 * unit)?;
            for w in [9.0, 7.0, 5.0, 3.0] {
                self.t.DrawGeometry(&shade, self.ink(0x0C1226, 0.055), w * unit, None);
            }
            let g = shape(0.0)?;
            self.t.DrawGeometry(&g, self.ink(0xFFFFFF, 1.0), 3.6 * unit, None);
            let s = self.stops(&[(0.0, colors[0], 1.0), (0.55, colors[1], 1.0), (1.0, colors[2], 1.0)])?;
            let p = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: pt(from), endPoint: pt(to) };
            let b = self.t.CreateLinearGradientBrush(&p, None, &s)?;
            self.t.FillGeometry(&g, &b, None);
            windows::core::Result::Ok(())
        };
        let _ = run();
    }
    /// Yari saydam cam govde (x, y, en, boy): soldan saga renk gecisi, ustte isik, ince acik kenar.
    pub(crate) fn cam(&self, (x, y, w, h): (f32, f32, f32, f32), radius: f32, unit: f32) {
        let i = 0.5 * unit;
        let rr = |i: f32| D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F { left: x + i, top: y + i, right: x + w - i, bottom: y + h - i },
            radiusX: (radius - i).max(0.0),
            radiusY: (radius - i).max(0.0),
        };
        let dolgu = |from: (f32, f32), to: (f32, f32), renk: &[(f32, Color, f32)]| unsafe {
            let p = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: pt(from), endPoint: pt(to) };
            let b = self.t.CreateLinearGradientBrush(&p, None, &self.stops(renk)?)?;
            self.t.FillRoundedRectangle(&rr(0.0), &b);
            windows::core::Result::Ok(())
        };
        let _ = dolgu((x, y), (x + w, y + h), &[(0.0, 0x17233B, 0.78), (0.55, 0x271F42, 0.78), (1.0, 0x14332F, 0.78)]);
        let _ = dolgu((x, y), (x, y + h), &[(0.0, 0xFFFFFF, 0.13), (0.5, 0xFFFFFF, 0.02), (1.0, 0xFFFFFF, 0.0)]);
        unsafe { self.t.DrawRoundedRectangle(&rr(i), self.ink(0xFFFFFF, 0.26), unit, None) };
    }
    /// Saydam cember.
    pub(crate) fn ripple(&self, center: (f32, f32), r: f32, c: Color, a: f32, width: f32) {
        let e = D2D1_ELLIPSE { point: pt(center), radiusX: r, radiusY: r };
        unsafe { self.t.DrawEllipse(&e, self.ink(c, a), width, None) };
    }
    pub(crate) fn text(&self, t: &Text, x: f32, y: f32, c: Color) {
        let opts = D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT;
        unsafe { self.t.DrawTextLayout(pt((x, y)), &t.layout, self.ink(c, 1.0), opts) };
    }
    pub(crate) fn text_a(&self, t: &Text, x: f32, y: f32, c: Color, a: f32) {
        let opts = D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT;
        unsafe { self.t.DrawTextLayout(pt((x, y)), &t.layout, self.ink(c, a), opts) };
    }
    /// Kesirli yer ve olcu (x, y, en, boy): hareket titremez.
    pub(crate) fn fill_f(&self, (x, y, w, h): (f32, f32, f32, f32), radius: f32, c: Color, a: f32) {
        let rect = D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + h };
        let rr = D2D1_ROUNDED_RECT { rect, radiusX: radius, radiusY: radius };
        unsafe { self.t.FillRoundedRectangle(&rr, self.ink(c, a)) };
    }
    pub(crate) fn text_center(&self, t: &Text, r: Rect, c: Color) {
        let (x, y) = (r.x as f32 + (r.w as f32 - t.w) / 2.0, r.y as f32 + (r.h as f32 - t.h) / 2.0);
        self.text(t, x.round(), y.round(), c);
    }
    pub(crate) fn clip(&self, r: Rect, f: impl FnOnce()) {
        unsafe { self.t.PushAxisAlignedClip(&rectf(r, 0.0), D2D1_ANTIALIAS_MODE_ALIASED) };
        f();
        unsafe { self.t.PopAxisAlignedClip() };
    }
}

/// Ustten alta 32 bit, on carpimli BGRA.
pub(crate) struct Dib {
    pub dc: HDC,
    pub bitmap: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u8,
    pub w: i32,
    pub h: i32,
}
impl Dib {
    pub(crate) fn new(w: i32, h: i32) -> Result<Self> {
        if w <= 0 || h <= 0 || i64::from(w) * i64::from(h) > 1 << 28 {
            return Err(ortak::Error::Os("gecersiz cizim boyutu".into()));
        }
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        unsafe {
            let dc = CreateCompatibleDC(None);
            if dc.is_invalid() {
                return Err(last_err("CreateCompatibleDC"));
            }
            let mut bits: *mut c_void = std::ptr::null_mut();
            match CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, None, 0) {
                Ok(bitmap) => {
                    let old = SelectObject(dc, bitmap);
                    Ok(Self { dc, bitmap, old, bits: bits.cast(), w, h })
                }
                Err(e) => {
                    let _ = DeleteDC(dc);
                    Err(os_err("CreateDIBSection", e))
                }
            }
        }
    }
    pub(crate) fn pixels_mut(&mut self) -> &mut [u8] {
        unsafe {
            let _ = GdiFlush();
            std::slice::from_raw_parts_mut(self.bits, (self.w * self.h * 4) as usize)
        }
    }
    #[cfg(test)]
    pub(crate) fn pixels(&self) -> &[u8] {
        unsafe {
            let _ = GdiFlush();
            std::slice::from_raw_parts(self.bits, (self.w * self.h * 4) as usize)
        }
    }
}
impl Drop for Dib {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.bitmap);
            let _ = DeleteDC(self.dc);
        }
    }
}

/// Ekran goruntulerine girmesin. Basarisizsa false.
pub(crate) fn exclude(hwnd: HWND) -> bool {
    let mut now = 0;
    unsafe {
        SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE).is_ok()
            && GetWindowDisplayAffinity(hwnd, &mut now).is_ok()
            && now == WDA_EXCLUDEFROMCAPTURE.0
    }
}

pub(crate) fn create(class: PCWSTR, ex: WINDOW_EX_STYLE, style: WINDOW_STYLE, r: Rect, owner: HWND) -> Result<HWND> {
    unsafe {
        let module = GetModuleHandleW(None).map_err(|e| os_err("GetModuleHandleW", e))?;
        CreateWindowExW(ex, class, w!("Ajan"), style, r.x, r.y, r.w, r.h, owner, None, module, None)
            .map_err(|e| os_err("CreateWindowExW", e))
    }
}

/// Tiklamalari geciren, odak almayan saydam pencere.
pub(crate) struct Layer {
    pub hwnd: HWND,
    image: Option<Dib>,
    shown: bool,
    pub excluded: bool,
}
impl Layer {
    pub(crate) fn new(class: PCWSTR) -> Result<Self> {
        let ex = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST;
        let hwnd = create(class, ex, WS_POPUP, Rect { x: 0, y: 0, w: 1, h: 1 }, HWND::default())?;
        Ok(Self { hwnd, image: None, shown: false, excluded: exclude(hwnd) })
    }
    pub(crate) fn set(&mut self, image: Dib) {
        self.image = Some(image);
    }
    /// Gosterilen goruntunun pikselleri; degisiklik sonraki `show` ile ekrana gider.
    pub(crate) fn piksel(&mut self) -> Option<&mut [u8]> {
        self.image.as_mut().map(Dib::pixels_mut)
    }
    /// `below`: onay karti aciksa onun hemen altinda kalir; kartin ustu asla cizilmez.
    pub(crate) fn show(&mut self, x: i32, y: i32, alpha: f32, below: Option<HWND>) {
        let Some(i) = &self.image else { return };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: (alpha.clamp(0.0, 1.0) * 255.0) as u8,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let (at, size, zero) = (POINT { x, y }, SIZE { cx: i.w, cy: i.h }, POINT::default());
        unsafe {
            let _ = UpdateLayeredWindow(
                self.hwnd, None, Some(&at), Some(&size), i.dc, Some(&zero), COLORREF(0), Some(&blend), ULW_ALPHA,
            );
            if !self.shown {
                let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW;
                let _ = SetWindowPos(self.hwnd, below.unwrap_or(HWND_TOPMOST), 0, 0, 0, 0, flags);
                self.shown = true;
            }
        }
    }
    pub(crate) fn hide(&mut self) {
        if self.shown {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            self.shown = false;
        }
        self.image = None;
    }
    pub(crate) fn shown(&self) -> bool {
        self.shown
    }
}
impl Drop for Layer {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

pub(crate) fn screens() -> Vec<Screen> {
    unsafe extern "system" fn each(m: HMONITOR, _: HDC, _: *mut RECT, out: LPARAM) -> BOOL {
        let out = &mut *(out.0 as *mut Vec<Screen>);
        let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let (mut dx, mut dy) = (96, 96);
        if GetMonitorInfoW(m, &mut i).as_bool() {
            let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
            let s = Screen { area: from_win(i.rcMonitor), work: from_win(i.rcWork), dpi: dx };
            // Birincil ekran basta.
            if i.dwFlags & 1 != 0 { out.insert(0, s) } else { out.push(s) }
        }
        TRUE
    }
    let mut out: Vec<Screen> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(each), LPARAM(&mut out as *mut _ as isize));
    }
    out
}
pub(crate) fn from_win(r: RECT) -> Rect {
    Rect { x: r.left, y: r.top, w: r.right - r.left, h: r.bottom - r.top }
}
pub(crate) fn cursor() -> (i32, i32) {
    let mut p = POINT::default();
    let _ = unsafe { GetCursorPos(&mut p) };
    (p.x, p.y)
}

pub(crate) fn draw_icon(g: &Gfx, d: &Dib, back: Color, front: Color) -> Result<()> {
    let s = d.w as f32;
    g.paint(d.dc, d.w, d.h, |p| {
        p.fill(Rect { x: 0, y: 0, w: d.w, h: d.h }, s * 0.36, back, 1.0);
        // Ada ve iki goz; 16 pikselde bulanmasin diye tam piksele oturur.
        let t = |v: f32| (s * v).round().max(1.0);
        let (x, h) = (t(0.0625), t(0.5));
        let y = ((s - h) / 2.0).round();
        p.fill_f((x, y, s - 2.0 * x, h), h / 2.0, 0x080A14, 1.0);
        let (w, b) = (t(0.125), t(0.125));
        for x in [t(0.28), s - t(0.28) - w] {
            p.fill_f((x, y + h / 2.0 - b, w, 2.0 * b), w / 2.0, front, 1.0);
        }
    })
}
/// Durum renginde kucuk ada simgesi.
pub(crate) fn tray_icon(g: &Gfx, size: i32, back: Color, front: Color) -> Result<HICON> {
    let dib = Dib::new(size, size)?;
    draw_icon(g, &dib, back, front)?;
    unsafe {
        let _ = GdiFlush();
        let mask = CreateBitmap(size, size, 1, 1, Some(vec![0u8; ((size + 15) / 16 * 2 * size) as usize].as_ptr().cast()));
        let info = ICONINFO { fIcon: TRUE, xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: dib.bitmap };
        let icon = CreateIconIndirect(&info).map_err(|e| os_err("CreateIconIndirect", e));
        let _ = DeleteObject(mask);
        icon
    }
}
pub(crate) fn pxf(v: f32, dpi: u32) -> f32 {
    v * dpi as f32 / 96.0
}
/// Yazi alaninin yuksekligi (piksel).
pub(crate) fn line_height(dpi: u32) -> i32 {
    px(22, dpi)
}
pub(crate) fn same(a: HWND, b: HWND) -> bool {
    a.0 == b.0
}
