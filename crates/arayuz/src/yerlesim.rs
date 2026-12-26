//! Saf yerlesim hesaplari. Girdi ve cikti fiziksel piksel; olculer 96 DPI'a gore verilir.
use ortak::Rect;

pub(crate) fn px(v: i32, dpi: u32) -> i32 {
    ((i64::from(v) * i64::from(dpi) + 48).div_euclid(96)) as i32
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Screen {
    pub area: Rect,
    /// Gorev cubugu disinda kalan alan.
    pub work: Rect,
    pub dpi: u32,
}

/// Noktayi iceren, yoksa en yakin ekran.
pub(crate) fn screen_at(screens: &[Screen], x: i32, y: i32) -> Option<Screen> {
    let away = |v: i32, lo: i32, len: i32| {
        let (v, lo) = (i64::from(v), i64::from(lo));
        (lo - v).max(v - (lo + i64::from(len) - 1)).max(0)
    };
    let far = |r: &Rect| i128::from(away(x, r.x, r.w)).pow(2) + i128::from(away(y, r.y, r.h)).pow(2);
    screens.iter().min_by_key(|s| far(&s.area)).copied()
}

pub(crate) fn clamp_into(x: i32, y: i32, w: i32, h: i32, to: Rect) -> (i32, i32) {
    (x.min(to.x + to.w - w).max(to.x), y.min(to.y + to.h - h).max(to.y))
}

pub(crate) fn overlaps(a: &Rect, b: &Rect) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}
pub(crate) fn union(a: Rect, b: Rect) -> Rect {
    if a.is_empty() {
        return b;
    }
    if b.is_empty() {
        return a;
    }
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    Rect { x, y, w: (a.x + a.w).max(b.x + b.w) - x, h: (a.y + a.h).max(b.y + b.h) - y }
}
pub(crate) fn intersect(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.max(b.x), a.y.max(b.y));
    let r = Rect { x, y, w: (a.x + a.w).min(b.x + b.w) - x, h: (a.y + a.h).min(b.y + b.h) - y };
    if r.is_empty() { Rect::default() } else { r }
}
pub(crate) fn grow(r: Rect, by: i32) -> Rect {
    Rect { x: r.x - by, y: r.y - by, w: r.w + 2 * by, h: r.h + 2 * by }
}

// ---- Komut cubugu ----

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct BarLayout {
    pub w: i32,
    pub h: i32,
    pub dot: Rect,
    pub mode_btn: Rect,
    pub edit: Rect,
    pub clear: Rect,
    pub chat: Rect,
    pub mic: Rect,
    pub stop: Rect,
    pub status: Rect,
}
pub(crate) fn bar_layout(dpi: u32, edit_h: i32) -> BarLayout {
    let p = |v| px(v, dpi);
    let (w, row, btn, pad, gap) = (p(580), p(52), p(30), p(12), p(6));
    let stop = Rect { x: w - pad - btn, y: (row - btn) / 2, w: btn, h: btn };
    let mic = Rect { x: stop.x - gap - btn, ..stop };
    let chat = Rect { x: mic.x - gap - btn, ..stop };
    let dot = Rect { x: p(16), y: (row - p(8)) / 2, w: p(8), h: p(8) };
    let mode_w = p(62);
    let mode_h = p(26);
    let mode_btn = Rect { x: dot.x + dot.w + p(10), y: (row - mode_h) / 2, w: mode_w, h: mode_h };
    let left = mode_btn.x + mode_btn.w + p(12);
    let reply_y = row + p(8);
    let clear_sz = p(24);
    let clear = Rect { x: w - pad - clear_sz, y: reply_y, w: clear_sz, h: clear_sz };
    BarLayout {
        w,
        h: p(106),
        dot,
        mode_btn,
        edit: Rect { x: left, y: (row - edit_h) / 2, w: chat.x - p(10) - left, h: edit_h },
        clear,
        chat,
        mic,
        stop,
        status: Rect { x: p(16), y: reply_y, w: clear.x - p(8) - p(16), h: p(40) },
    }
}

/// Kayitli yer hala bir ekrandaysa orasi, degilse verilen ekranin ust ortasi.
pub(crate) fn place_bar(saved: Option<(i32, i32)>, w: i32, h: i32, screens: &[Screen], home: &Screen) -> (i32, i32) {
    if let Some((x, y)) = saved {
        let (cx, cy) = (x.saturating_add(w / 2), y.saturating_add(h / 2));
        if let Some(s) = screens.iter().find(|s| s.area.contains(cx, cy)) {
            return clamp_into(x, y, w, h, s.work);
        }
    }
    let r = home.work;
    clamp_into(r.x + (r.w - w) / 2, r.y + px(14, home.dpi), w, h, r)
}

pub(crate) fn parse_place(s: &str) -> Option<(i32, i32)> {
    let mut it = s.split_whitespace().map(str::parse::<i32>);
    match (it.next(), it.next(), it.next()) {
        (Some(Ok(x)), Some(Ok(y)), None) => Some((x, y)),
        _ => None,
    }
}

// ---- Onay karti ----

pub(crate) const CARD_W: i32 = 420;
const CARD_PAD: i32 = 20;
const BOX_PAD: i32 = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CardLayout {
    pub w: i32,
    pub h: i32,
    pub title: Rect,
    /// Ayrinti kutusu; `text` icindeki gorunen metin alani.
    pub frame: Rect,
    pub text: Rect,
    pub hint: Rect,
    pub deny: Rect,
    pub allow: Rect,
    /// En buyuk kaydirma; 0 ise metnin tamami gorunur.
    pub max_scroll: i32,
}
/// Baslik ve ayrintinin satir kirma genislikleri.
pub(crate) fn card_text_widths(dpi: u32) -> (i32, i32) {
    (px(CARD_W - 2 * CARD_PAD, dpi), px(CARD_W - 2 * CARD_PAD - 2 * BOX_PAD - 6, dpi))
}
pub(crate) fn card_layout(dpi: u32, work_h: i32, title_h: i32, detail_h: i32, hint_h: i32) -> CardLayout {
    let p = |v| px(v, dpi);
    let (w, pad, inner) = (p(CARD_W), p(CARD_PAD), p(CARD_W - 2 * CARD_PAD));
    let title = Rect { x: pad, y: p(18), w: inner, h: title_h };
    let top = title.y + title.h + p(12);
    // Metin disinda kalan her sey: dugmeler, ipucu, bosluklar.
    let below = p(12) + hint_h + p(12) + p(36) + p(18);
    let room = (work_h - p(48) - top - below - 2 * p(BOX_PAD)).min(p(300)).max(p(40));
    let text_h = detail_h.max(p(18)).min(room);
    let frame = Rect { x: pad, y: top, w: inner, h: text_h + 2 * p(BOX_PAD) };
    let text = Rect { x: pad + p(BOX_PAD), y: top + p(BOX_PAD), w: card_text_widths(dpi).1, h: text_h };
    let hint = Rect { x: pad, y: frame.y + frame.h + p(12), w: inner, h: hint_h };
    let (bh, by) = (p(36), hint.y + hint_h + p(12));
    let half = (inner - p(10)) / 2;
    let deny = Rect { x: pad, y: by, w: half, h: bh };
    let allow = Rect { x: pad + inner - half, y: by, w: half, h: bh };
    CardLayout { w, h: by + bh + p(18), title, frame, text, hint, deny, allow, max_scroll: (detail_h - text_h).max(0) }
}
/// (ust, boy) - kaydirma tutamaci.
pub(crate) fn thumb(view: i32, max_scroll: i32, scroll: i32, min: i32) -> (i32, i32) {
    let h = (i64::from(view) * i64::from(view) / i64::from((view + max_scroll).max(1))) as i32;
    let h = h.max(min).min(view);
    ((i64::from(view - h) * i64::from(scroll) / i64::from(max_scroll.max(1))) as i32, h)
}

// ---- Numara rozetleri ----

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Badge {
    pub no: u32,
    pub rect: Rect,
    pub dpi: u32,
}
/// Rozet once ogenin yanina, yer yoksa kosesine konur; rozetler asla ust uste binmez.
/// Opensky `controls/numbers.js` yerlesiminden uyarlandi (MIT).
pub(crate) fn badges(items: &[(u32, Rect)], screens: &[Screen]) -> Vec<Badge> {
    let mut out: Vec<Badge> = Vec::new();
    let mut order: Vec<&(u32, Rect)> = items.iter().filter(|(_, r)| !r.is_empty()).collect();
    order.sort_by_key(|(no, r)| (r.y, r.x, *no));
    for (no, r) in &order {
        let (cx, cy) = r.center();
        let Some(s) = screens.iter().find(|s| s.area.contains(cx, cy)) else { continue };
        let p = |v| px(v, s.dpi);
        let (h, gap) = (p(20), p(3));
        let w = h + p(7) * (no.max(&1).ilog10() as i32);
        let at = |x, y| Rect { x, y, w, h };
        let free = |b: &Rect| union(*b, s.area) == s.area && !out.iter().any(|o| overlaps(&grow(o.rect, 1), b));
        // Ogeyi iceren kaplar (pencere, grup) engel sayilmaz.
        let holds = |o: &Rect| *o != *r && union(*o, *r) == *o;
        let clear = |b: &Rect| free(b) && !order.iter().any(|(_, o)| !holds(o) && overlaps(o, b));
        let (mx, my) = (cx - w / 2, cy - h / 2);
        let beside =
            [at(r.x - w - gap, my), at(r.x + r.w + gap, my), at(mx, r.y + r.h + gap), at(mx, r.y - h - gap)];
        let (left, right) = (r.x - w / 3, r.x + r.w - w * 2 / 3);
        let (top, bottom) = (r.y - h / 3, r.y + r.h - h * 2 / 3);
        let corners = [(left, top), (right, top), (left, bottom), (right, bottom), (mx, my)].map(|(x, y)| {
            let (x, y) = clamp_into(x, y, w, h, s.area);
            at(x, y)
        });
        let pick = beside.into_iter().find(clear).or_else(|| corners.into_iter().chain(beside).find(free));
        // Hicbir yere sigmayan rozet atlanir; yanlis ogeyi gostermekten iyidir.
        if let Some(rect) = pick {
            out.push(Badge { no: *no, rect, dpi: s.dpi });
        }
    }
    out
}

// ---- Gosterge animasyonu ----

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct PointerFrame {
    pub x: f32,
    pub y: f32,
    /// Hareket yonune egilme (radyan).
    pub tilt: f32,
    pub alpha: f32,
    pub done: bool,
}
pub(crate) const HOLD_MS: f32 = 650.0;
pub(crate) const FADE_MS: f32 = 260.0;
/// Uzak hedefe daha uzun surede gider; ayni yerdeyse beklenmez.
pub(crate) fn glide_ms(from: (i32, i32), to: (i32, i32)) -> u32 {
    let d = ((to.0 - from.0) as f32).hypot((to.1 - from.1) as f32);
    if d < 3.0 { 0 } else { (150.0 + 9.0 * d.sqrt()).min(420.0) as u32 }
}
/// Yumusak kalkar, yumusak durur, hafif bir yay cizer; sonra bekler ve solar.
pub(crate) fn pointer_frame(from: (i32, i32), to: (i32, i32), travel_ms: u32, t_ms: f32) -> PointerFrame {
    let travel = travel_ms as f32;
    let t = if travel <= 0.0 { 1.0 } else { (t_ms / travel).clamp(0.0, 1.0) };
    let e = t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let (dx, dy) = ((to.0 - from.0) as f32, (to.1 - from.1) as f32);
    // Yay: yolun ortasinda en genis, iki ucta sifir.
    let bend = 4.0 * e * (1.0 - e) * (dx.hypot(dy) * 0.07).min(42.0) / dx.hypot(dy).max(1.0) * if dx < 0.0 { -1.0 } else { 1.0 };
    let speed = if travel > 0.0 { 30.0 * t * t * (1.0 - t) * (1.0 - t) / travel } else { 0.0 };
    let tilt = (dx * speed * 0.05).clamp(-0.2, 0.2);
    let over = t_ms - travel - HOLD_MS;
    let alpha = (1.0 - over / FADE_MS).clamp(0.0, 1.0);
    let (x, y) = (from.0 as f32 + dx * e + dy * bend, from.1 as f32 + dy * e - dx * bend);
    PointerFrame { x, y, tilt, alpha, done: over >= FADE_MS }
}

/// Ok ucu ucgeni.
pub(crate) fn arrow_head(from: (f32, f32), to: (f32, f32), size: f32) -> [(f32, f32); 3] {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let len = dx.hypot(dy).max(0.001);
    let (ux, uy) = (dx / len, dy / len);
    let (bx, by) = (to.0 - ux * size, to.1 - uy * size);
    let half = size * 0.55;
    [to, (bx - uy * half, by + ux * half), (bx + uy * half, by - ux * half)]
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn r(x: i32, y: i32, w: i32, h: i32) -> Rect {
        Rect { x, y, w, h }
    }
    fn screens() -> Vec<Screen> {
        vec![
            Screen { area: r(0, 0, 1920, 1080), work: r(0, 0, 1920, 1040), dpi: 96 },
            Screen { area: r(-2560, -200, 2560, 1440), work: r(-2560, -200, 2560, 1400), dpi: 144 },
        ]
    }
    fn within(a: &Rect, b: &Rect) -> bool {
        union(*a, *b) == *b
    }

    #[test]
    fn olcekleme() {
        assert_eq!((px(10, 96), px(10, 144), px(1, 120), px(-10, 192)), (10, 15, 1, -20));
    }
    #[test]
    fn cubuk_parcalari_tasmaz_ve_cakismaz() {
        for dpi in [96, 120, 144, 168, 192] {
            let l = bar_layout(dpi, px(22, dpi));
            let all = r(0, 0, l.w, l.h);
            let parts = [l.dot, l.mode_btn, l.edit, l.clear, l.chat, l.mic, l.stop, l.status];
            for (i, a) in parts.iter().enumerate() {
                assert!(within(a, &all), "{dpi} {a:?}");
                assert!(parts[..i].iter().all(|b| !overlaps(a, b)), "{dpi} {a:?}");
            }
        }
    }
    #[test]
    fn cubugun_yeri() {
        let s = screens();
        assert_eq!(place_bar(None, 500, 70, &s, &s[0]), (710, 14));
        assert_eq!(place_bar(Some((-600, 900)), 500, 70, &s, &s[0]), (-600, 900));
        assert_eq!(place_bar(Some((1600, 1000)), 500, 70, &s, &s[0]), (1420, 970), "ekrana sigdirilir");
        assert_eq!(place_bar(Some((9000, 9000)), 500, 70, &s, &s[0]), (710, 14), "ekran cikarilmis");
        assert_eq!(place_bar(Some((i32::MAX, i32::MAX)), 500, 70, &s, &s[0]), (710, 14));
        assert_eq!(parse_place("-5 12\n"), Some((-5, 12)));
        assert!(parse_place("5").is_none() && parse_place("a b").is_none() && parse_place("1 2 3").is_none());
    }
    #[test]
    fn kart_her_olcekte_ekrana_sigar() {
        for dpi in [96, 144, 192] {
            for (work, detail) in [(1040, 40), (1040, 90_000), (700, 5000), (2000, 0)] {
                let l = card_layout(dpi, work, px(22, dpi), detail, px(32, dpi));
                let all = r(0, 0, l.w, l.h);
                for part in [l.title, l.frame, l.hint, l.deny, l.allow] {
                    assert!(within(&part, &all));
                }
                assert!(within(&l.text, &l.frame));
                assert!(!overlaps(&l.deny, &l.allow) && !overlaps(&l.frame, &l.hint) && !overlaps(&l.hint, &l.allow));
                assert!(l.h <= work, "{dpi} {work}: {}", l.h);
                assert_eq!(l.max_scroll > 0, detail > l.text.h);
            }
        }
    }
    #[test]
    fn kaydirma_tutamaci() {
        assert_eq!(thumb(100, 100, 0, 20), (0, 50));
        assert_eq!(thumb(100, 100, 100, 20), (50, 50));
        assert_eq!(thumb(100, 100_000, 100_000, 20), (80, 20));
    }
    #[test]
    fn ekran_secimi() {
        let s = screens();
        assert_eq!(screen_at(&s, -10, 5).unwrap().dpi, 144);
        assert_eq!(screen_at(&s, 5000, 5).unwrap().dpi, 96);
        assert!(screen_at(&[], 0, 0).is_none());
        // Bozuk koordinat tasip en uzak ekrani secmesin.
        assert_eq!(screen_at(&s, i32::MIN, i32::MIN), screen_at(&s, -1_000_000, -1_000_000));
    }
    #[test]
    fn rozet_yanda_yer_varsa_ogeyi_ortmez() {
        let item = r(300, 300, 100, 30);
        let b = badges(&[(1, item)], &screens());
        assert!(!overlaps(&b[0].rect, &item));
        // Kapsayan pencere engel degildir.
        let b = badges(&[(1, r(0, 0, 1900, 1000)), (2, item)], &screens());
        assert!(!overlaps(&b.iter().find(|b| b.no == 2).unwrap().rect, &item));
    }
    #[test]
    fn rozetler_cakismaz_ve_ekranda_kalir() {
        let s = screens();
        let mut items =
            vec![(1, r(0, 0, 1920, 1080)), (2, r(0, 0, 5, 5)), (3, r(1900, 1060, 20, 20)), (4, r(5000, 0, 9, 9))];
        for i in 0..300 {
            items.push((i as u32 + 5, r(-2500 + (i % 25) * 47, -150 + (i / 25) * 26, 45, 24)));
        }
        let b = badges(&items, &s);
        assert!(b.len() > 100 && b.iter().all(|b| b.no != 4), "{}", b.len());
        for (i, a) in b.iter().enumerate() {
            assert!(s.iter().any(|s| within(&a.rect, &s.area)), "{a:?}");
            assert!(b[..i].iter().all(|o| !overlaps(&o.rect, &a.rect)), "{a:?}");
        }
        // Ayni yerdeki iki oge iki ayri rozet alir.
        assert_eq!(badges(&[(1, r(50, 50, 10, 10)), (2, r(50, 50, 10, 10))], &s).len(), 2);
    }
    #[test]
    fn gosterge_zamaninda_varir_ve_solar() {
        let f = |t| pointer_frame((0, 0), (100, 50), 120, t);
        assert_eq!((f(0.0).x, f(0.0).alpha), (0.0, 1.0));
        assert!(f(60.0).x > 50.0);
        assert_eq!((f(120.0).x, f(120.0).y, f(120.0).done), (100.0, 50.0, false));
        assert!(f(120.0 + HOLD_MS + FADE_MS / 2.0).alpha < 0.6);
        assert!(f(120.0 + HOLD_MS + FADE_MS).done);
        assert_eq!(pointer_frame((0, 0), (100, 50), 0, 0.0).x, 100.0, "sure 0: beklemez");
    }
    #[test]
    fn ok_ucu() {
        let h = arrow_head((0.0, 0.0), (10.0, 0.0), 4.0);
        assert_eq!(h[0], (10.0, 0.0));
        assert!((h[1].0 - 6.0).abs() < 0.01 && (h[1].1 + h[2].1).abs() < 0.01);
        assert!(arrow_head((1.0, 1.0), (1.0, 1.0), 4.0).iter().all(|p| p.0.is_finite() && p.1.is_finite()));
    }
}
