//! Dinamik ada: ekranin ust ortasinda, yalniz isi varken gorunen siyah hap. Odak almaz; calisirken
//! tiklamalari arkaya gecirir (sol Ctrl basiliyken gecirmez). Sorular onay kartinda, yazisma sohbet
//! penceresindedir; ada onlar acikken cekilir.
use crate::cizim::*;
use crate::pencere::*;
use crate::surat::{self, Ifade, Surat};
use crate::yerlesim::*;
use crate::{Status, UiEvent};
use ortak::{Rect, Result};
use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub(crate) const CLASS: PCWSTR = w!("Ajan.Arayuz.Ada");
const EN: i32 = 468;
const BOY: i32 = 236;
const SATIR: i32 = 46;
const UST: f32 = 8.0;
const YAZI_EN: f32 = 372.0;
const HAYALET: f32 = 0.16;
/// Fare bu kadar yaklasinca saydamlasir.
const YAKIN: i32 = 28;
/// Uzun cevabin adada gorunen kismi.
const UZUN: usize = 330;

const MAVI: Color = 0x38BDF8;
const YESIL: Color = 0x34D399;
const MOR: Color = 0xC084FC;
const TURKUAZ: Color = 0x22D3EE;
const KIRMIZI: Color = 0xFB7185;
const YAZI: Color = 0xF5F6FA;
const SOLUK: Color = 0xA1A6B4;
/// Cam ada acik zemin ustunde de okunsun.
const SOLUK_CAM: Color = 0xD3D7E2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Yuz {
    #[default]
    Gizli,
    /// Surekli dinleme (mor) ya da ekran izleme (turkuaz) acik: ust kenarda ince cizgi.
    Cizgi,
    Hap,
    /// Sag Ctrl tutuluyor.
    Bekle,
    Dinle,
    Calis,
    Bitti,
}

/// Durgun goruntuyu belirleyenler: yuz, ileti turu, durmus mu, cam mi, surekli dinleme, izleme, saydamlik, ifade.
type Cizilen = (Yuz, Option<Tur>, bool, bool, bool, bool, f32, Option<Ifade>);
/// Yuz varken yazi bu kadar saga kayar.
const YUZ_PAYI: f32 = 20.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tur {
    /// "...": suren isin adimi.
    Surer,
    Bilgi,
    Sonuc,
}

/// Yuzu belirleyen her sey.
#[derive(Debug, Clone, Copy, Default)]
struct Girdi {
    /// Onay karti ya da sohbet acik.
    ortulu: bool,
    dinle: bool,
    bekle: bool,
    calis: bool,
    ileti: Option<Tur>,
    sohbet: bool,
    tam_ekran: bool,
    /// Tam ekrandayken kullanici seslendi: cevabi gorsun.
    cagrildi: bool,
    hap: bool,
}
fn yuz(g: Girdi) -> Yuz {
    let bos = if g.sohbet { Yuz::Cizgi } else { Yuz::Gizli };
    if g.ortulu {
        return bos;
    }
    if g.dinle {
        return Yuz::Dinle;
    }
    if g.bekle {
        return Yuz::Bekle;
    }
    if g.tam_ekran && !g.cagrildi {
        return bos;
    }
    match g.ileti {
        // Is surerken gelen cevap da gorunur; suresi dolunca adima donulur.
        Some(Tur::Sonuc | Tur::Bilgi) => Yuz::Bitti,
        Some(Tur::Surer) => Yuz::Calis,
        None if g.calis => Yuz::Calis,
        None if g.sohbet => Yuz::Cizgi,
        None if g.hap && !g.tam_ekran => Yuz::Hap,
        None => Yuz::Gizli,
    }
}

/// Isaretleme gosterilmez; bos satirlar atilir.
fn sade(s: &str) -> String {
    let t = s
        .lines()
        .map(|l| l.trim().trim_start_matches('#').trim_start())
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
        .replace("**", "")
        .replace('`', "");
    let t = crate::metin::visible(&t);
    if t.chars().count() > UZUN {
        let k: String = t.chars().take(UZUN).collect();
        return format!("{}… (devamı için tıkla)", k.trim_end());
    }
    t
}
fn omur(tur: Tur, harf: usize) -> Duration {
    match tur {
        Tur::Surer => Duration::from_secs(90),
        Tur::Bilgi => Duration::from_millis((3000 + harf as u64 * 40).min(9000)),
        Tur::Sonuc => Duration::from_millis((2400 + harf as u64 * 45).min(16_000)),
    }
}

/// Adadaki yuzun ifadesi; None: bu gorunumde yuz yok.
fn ifade(h: &Hal, durmus: bool, konusuyor: bool, imlec: bool) -> Option<Ifade> {
    Some(match h.yuz {
        Yuz::Hap if durmus => Ifade::Hata,
        Yuz::Hap => Ifade::Uyku,
        Yuz::Dinle => Ifade::Dinle,
        Yuz::Calis | Yuz::Bitti if konusuyor => Ifade::Konus,
        Yuz::Calis if imlec => Ifade::Calis,
        Yuz::Calis => Ifade::Dusun,
        Yuz::Bitti if durmus || surat::olumsuz(&h.metin) => Ifade::Hata,
        Yuz::Bitti if h.metin.trim_end().ends_with('?') => Ifade::Soru,
        Yuz::Bitti if h.ileti.as_ref().is_some_and(|i| i.tur == Tur::Bilgi) => Ifade::Duz,
        Yuz::Bitti => Ifade::Bitti,
        Yuz::Gizli | Yuz::Cizgi | Yuz::Bekle => return None,
    })
}

/// Sonumlu yay.
#[derive(Debug, Clone, Copy, Default)]
struct Yay {
    x: f32,
    v: f32,
    hedef: f32,
}
impl Yay {
    const Z: f32 = 0.66;
    const W: f32 = 15.0;
    fn ilerle(&mut self, dt: f32) {
        // Kucuk adimlar: dusuk kare hizinda da kararli.
        let n = (dt / 0.004).ceil().max(1.0);
        let h = dt / n;
        for _ in 0..n as i32 {
            let a = Self::W * Self::W * (self.hedef - self.x) - 2.0 * Self::Z * Self::W * self.v;
            self.v += a * h;
            self.x += self.v * h;
        }
        if self.durdu() {
            (self.x, self.v) = (self.hedef, 0.0);
        }
    }
    fn durdu(&self) -> bool {
        (self.x - self.hedef).abs() < 0.12 && self.v.abs() < 1.5
    }
}

struct Ileti {
    tur: Tur,
    metin: String,
    /// Omrunun basladigi an. Sonuc, ilk gorundugu anda baslar: film ya da kart sirasinda kaybolmaz.
    bas: Option<Instant>,
}
impl Ileti {
    fn omru(&self) -> Duration {
        omur(self.tur, self.metin.chars().count())
    }
}
#[derive(Default)]
struct Hal {
    yuz: Yuz,
    /// Yuzun yazisi ve cizilecek hali.
    metin: String,
    yazi: Option<Text>,
    genis: bool,
    en: Yay,
    boy: Yay,
    ust: Yay,
    /// Icerigin belirmeye basladigi an.
    yeni: Option<Instant>,
    /// Gorunurluk (hayalet).
    isik: f32,
    son: Option<Instant>,
    ileti: Option<Ileti>,
    dib: Option<Dib>,
    gosterildi: bool,
    dpi: u32,
    /// Pencerenin sol ustu.
    yer: (i32, i32),
    seviye: f32,
    /// Durgun yuzun son cizimi; degismedikce yeniden cizilmez.
    cizildi: Option<Cizilen>,
    surat: Surat,
    /// Gorunen ifade; None: yuz kapali.
    ifade: Option<Ifade>,
    sakin: bool,
}
impl Hal {
    fn oynuyor(&self) -> bool {
        self.gosterildi
            && (!(self.en.durdu() && self.boy.durdu() && self.ust.durdu())
                || matches!(self.yuz, Yuz::Dinle | Yuz::Bekle)
                || (self.ifade.is_some() && !self.surat.durdu())
                || self.yeni.is_some_and(|t| t.elapsed() < Duration::from_millis(260)))
    }
    /// Hapin pencere icindeki yeri (piksel).
    fn hap(&self) -> Rect {
        let k = |v: f32| (v * self.dpi as f32 / 96.0).round() as i32;
        let (w, h) = (k(self.en.x), k(self.boy.x));
        Rect { x: (px(EN, self.dpi) - w) / 2, y: k(self.ust.x), w, h }
    }
    /// Sagdaki dugme.
    fn dugme(&self) -> Option<Rect> {
        if !matches!(self.yuz, Yuz::Dinle | Yuz::Calis) {
            return None;
        }
        let (r, p) = (self.hap(), |v| px(v, self.dpi));
        Some(Rect { x: r.x + r.w - p(39), y: r.y + (r.h - p(30)) / 2, w: p(30), h: p(30) })
    }
}

/// Basili fare: nerede, ne zaman, dugme uzerinde mi, surukleniyor mu, konusma basladi mi.
#[derive(Clone, Copy)]
struct Basis {
    x: i32,
    merkez: i32,
    an: Instant,
    /// Kanca da gordu: baska programin gonderdigi ileti degil.
    fiziksel: bool,
    /// Dugme bu andan beri basili gorunmuyor.
    yok: Option<Instant>,
    dugme: bool,
    surukle: bool,
    konus: Option<Instant>,
}

pub(crate) struct Ada {
    pub hwnd: HWND,
    pub excluded: bool,
    hal: RefCell<Hal>,
    /// Hapin ekrandaki yatay ortasi ve ekranin ustu; None: imlecin ekraninin ortasi.
    yer: Cell<Option<(i32, i32)>>,
    basis: Cell<Option<Basis>>,
    gecirgen: Cell<bool>,
    cagrildi: Cell<Option<Instant>>,
}

/// On plandaki pencere bu ekrani tamamen kapliyor mu (film, oyun, sunum).
fn tam_ekran(s: &Screen) -> bool {
    let Some(h) = other_foreground() else { return false };
    unsafe {
        let mut r = RECT::default();
        if GetWindowRect(h, &mut r).is_err() || GetWindowLongW(h, GWL_STYLE) as u32 & WS_CAPTION.0 == WS_CAPTION.0 {
            return false;
        }
        let mut b = [0u16; 32];
        let n = GetClassNameW(h, &mut b).max(0) as usize;
        let sinif = String::from_utf16_lossy(&b[..n]);
        let r = from_win(r);
        union(r, s.area) == r && !matches!(sinif.as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd" | "XamlExplorerHostIslandWindow")
    }
}

impl Ada {
    pub(crate) fn new(app: &App) -> Result<Self> {
        let ex = WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST;
        let hwnd = create(CLASS, ex, WS_POPUP, Rect { x: 0, y: 0, w: 1, h: 1 }, HWND::default())?;
        let yer = Self::dosya(app).and_then(|f| std::fs::read_to_string(f).ok());
        Ok(Self {
            hwnd,
            excluded: exclude(hwnd),
            hal: RefCell::default(),
            yer: Cell::new(yer.as_deref().and_then(parse_place)),
            basis: Cell::new(None),
            gecirgen: Cell::new(false),
            cagrildi: Cell::new(None),
        })
    }
    fn dosya(app: &App) -> Option<std::path::PathBuf> {
        Some(app.cfg.place_file.as_ref()?.with_file_name("ada.txt"))
    }

    /// Adanin ekrani ve hapin yatay ortasi.
    pub(crate) fn konum(&self) -> Option<(Screen, i32)> {
        let all = screens();
        if let Some((x, y)) = self.yer.get() {
            if let Some(s) = all.iter().find(|s| s.area.contains(x, y)) {
                return Some((*s, x));
            }
        }
        let (cx, cy) = cursor();
        let s = screen_at(&all, cx, cy)?;
        Some((s, s.area.x + s.area.w / 2))
    }
    /// Verilen genislikteki pencerenin, adanin yerine gore sol ustu.
    pub(crate) fn altinda(&self, w: i32, h: i32) -> Option<(Screen, i32, i32)> {
        let (s, x) = self.konum()?;
        let (x, y) = clamp_into(x - w / 2, s.work.y + px(UST as i32, s.dpi), w, h, s.work);
        Some((s, x, y))
    }
    pub(crate) fn yer_sec(&self, app: &App, x: i32, y: i32) {
        let all = screens();
        let Some(s) = screen_at(&all, x, y) else { return };
        // Ortaya yakin birakilirsa ortaya oturur.
        let orta = s.area.x + s.area.w / 2;
        let x = if (x - orta).abs() < px(24, s.dpi) { orta } else { x.clamp(s.area.x, s.area.x + s.area.w - 1) };
        self.yer.set(Some((x, s.area.y)));
        if let Some(f) = Self::dosya(app) {
            let _ = std::fs::write(f, format!("{x} {}", s.area.y));
        }
    }

    pub(crate) fn soyle(&self, metin: &str, tur: Tur) {
        let mut h = self.hal.borrow_mut();
        let metin = sade(metin);
        h.ileti = (!metin.is_empty()).then(|| Ileti { tur, metin, bas: (tur != Tur::Sonuc).then(Instant::now) });
    }
    pub(crate) fn seslenildi(&self) {
        self.cagrildi.set(Some(Instant::now()));
    }
    pub(crate) fn gorunur(&self) -> bool {
        self.hal.try_borrow().is_ok_and(|h| h.gosterildi)
    }
    pub(crate) fn oynuyor(&self) -> bool {
        self.hal.try_borrow().is_ok_and(|h| h.oynuyor())
    }
    /// Basili fare ya da bekleyen ileti var: yoklama surmeli.
    pub(crate) fn bekliyor(&self) -> bool {
        self.basis.get().is_some()
            || self.hal.try_borrow().is_ok_and(|h| h.gosterildi && !(matches!(h.yuz, Yuz::Cizgi | Yuz::Hap) && !h.oynuyor()))
    }
    /// Durgun cizgi/hap ya da tam ekranin bitmesini bekleyen ileti: seyrek yoklama yeter.
    pub(crate) fn seyrek(&self, app: &App) -> bool {
        app.ada_hap.get() || self.hal.try_borrow().is_ok_and(|h| h.gosterildi || h.ileti.is_some())
    }
    /// Ekran duzeni ya da olcegi degisti.
    pub(crate) fn yenile(&self, app: &App) {
        if let Ok(mut h) = self.hal.try_borrow_mut() {
            if !h.gosterildi {
                return;
            }
            let Some((s, x)) = self.konum() else { return };
            h.dpi = s.dpi;
            if !app.cfg.offscreen {
                h.yer = self.sol_ust(&s, x);
            }
            // Yazi yeni olcekte yeniden kurulsun.
            h.metin = "\0".into();
            h.cizildi = None;
        }
        app.sync();
    }

    /// Yuzu ve hedef olculeri gunceller; `app.sync` ve her kare cagirir.
    pub(crate) fn guncelle(&self, app: &App) {
        self.basili_yokla(app);
        let Ok(mut h) = self.hal.try_borrow_mut() else { return };
        let h = &mut *h;
        let acik = app.ada.get();
        let imlec = {
            let (x, y) = cursor();
            let r = h.hap();
            let r = Rect { x: r.x + h.yer.0, y: r.y + h.yer.1, ..r };
            (h.gosterildi && r.contains(x, y), h.gosterildi && grow(r, px(YAKIN, h.dpi.max(96))).contains(x, y))
        };
        // Okunan uzun cevap imlec ustundeyken kaybolmaz.
        let konusma = if app.yuz.get() { (app.cfg.konusma)() } else { None };
        // Sesli okunan cevap da soz bitene dek durur.
        let okunuyor = h.yuz == Yuz::Bitti && (h.genis && imlec.0 || konusma.is_some());
        if h.yuz == Yuz::Bitti {
            if let Some(i) = h.ileti.as_mut() {
                let b = *i.bas.get_or_insert_with(Instant::now);
                if okunuyor && i.omru().saturating_sub(b.elapsed()) < Duration::from_millis(1500) {
                    i.bas = Some(Instant::now() - i.omru().saturating_sub(Duration::from_millis(1500)));
                }
            }
        }
        let suren = app.dinleme.get();
        let hazirlaniyor = suren.is_none() && h.ileti.as_ref().is_some_and(|i| i.tur == Tur::Surer && i.metin == "Dinliyorum…");
        // Sohbet acikken ileti orada okunur.
        let sohbette = app.bar.get().is_some_and(|b| b.visible.get());
        if h.ileti.as_ref().is_some_and(|i| sohbette && i.tur != Tur::Surer || i.bas.is_some_and(|b| b.elapsed() > i.omru())) {
            h.ileti = None;
        }
        let dinle = hazirlaniyor || (suren.is_some() && (!app.chat_mode.get() || app.konustu.get()));
        let ortulu = app.card.borrow().is_some() || sohbette;
        // Is gorunur degilken ekran sorgulanmaz.
        let olasi = dinle || app.calisiyor() || h.ileti.is_some() || app.ada_hap.get() || app.chat_mode.get() || app.izleme.get();
        let tam = acik && olasi && !ortulu && !app.cfg.offscreen && self.konum().is_some_and(|(s, _)| tam_ekran(&s));
        let bekle = app.sag.borrow().dolum(app.ms());
        let g = Girdi {
            ortulu,
            dinle,
            bekle: bekle.is_some(),
            calis: app.calisiyor(),
            ileti: h.ileti.as_ref().map(|i| i.tur),
            sohbet: app.chat_mode.get() || app.izleme.get(),
            tam_ekran: tam,
            cagrildi: self.cagrildi.get().is_some(),
            hap: app.ada_hap.get(),
        };
        let yeni = if acik { yuz(g) } else { Yuz::Gizli };
        // Dinleme birkac an sonra baslar, model de arada sessiz kalabilir.
        let bosta = !g.dinle && !g.bekle && !g.calis && g.ileti.is_none();
        match self.cagrildi.get() {
            Some(t) if bosta && t.elapsed() > Duration::from_secs(4) => self.cagrildi.set(None),
            Some(_) if !bosta => self.cagrildi.set(Some(Instant::now())),
            _ => {}
        }
        self.yuzu_degistir(app, h, yeni);
        if !h.gosterildi {
            return;
        }
        // Calisirken tik hep arkaya gecer: Ajan kendi adasina tiklamaz.
        let ctrl = app.physical.sol_ctrl();
        let gecsin = matches!(h.yuz, Yuz::Calis | Yuz::Cizgi | Yuz::Gizli)
            || (h.yuz == Yuz::Bitti && (!h.genis || app.calisiyor()));
        let gecsin = gecsin && !ctrl && self.basis.get().is_none();
        if self.gecirgen.replace(gecsin) != gecsin {
            unsafe {
                let ex = GetWindowLongW(self.hwnd, GWL_EXSTYLE) as u32;
                let t = WS_EX_TRANSPARENT.0;
                SetWindowLongW(self.hwnd, GWL_EXSTYLE, (if gecsin { ex | t } else { ex & !t }) as i32);
            }
        }
        let isik = if gecsin && imlec.1 && h.yuz != Yuz::Cizgi { HAYALET } else { 1.0 };
        self.kare(app, h, isik, bekle.unwrap_or(0.0), suren, konusma);
    }

    fn yuzu_degistir(&self, app: &App, h: &mut Hal, yeni: Yuz) {
        let metin = match yeni {
            Yuz::Calis => match &h.ileti {
                Some(i) if i.tur == Tur::Surer => i.metin.lines().next().unwrap_or_default().to_owned(),
                _ => "Çalışıyor…".into(),
            },
            Yuz::Bitti => h.ileti.as_ref().map(|i| i.metin.clone()).unwrap_or_default(),
            _ => String::new(),
        };
        if yeni == h.yuz && metin == h.metin {
            return;
        }
        if yeni != Yuz::Gizli && !h.gosterildi {
            let Some((s, x)) = self.konum() else { return };
            h.dpi = s.dpi;
            h.yer = self.sol_ust(&s, x);
            if app.cfg.offscreen {
                h.yer = (-20_000, -20_000);
            }
            (h.en, h.boy, h.ust) = (Yay { x: 96.0, ..Yay::default() }, Yay { x: 26.0, ..Yay::default() }, Yay { x: -40.0, ..Yay::default() });
            h.isik = 1.0;
            h.son = None;
            h.sakin = surat::sakin();
        }
        let pay = if app.yuz.get() { YUZ_PAYI } else { 0.0 };
        let (mut en, mut boy, mut ust) = match yeni {
            Yuz::Gizli => (h.en.hedef.min(200.0), h.boy.hedef.min(SATIR as f32), -(h.boy.hedef + 14.0)),
            Yuz::Cizgi => (130.0, 4.0, 0.0),
            Yuz::Hap | Yuz::Bekle => (96.0, 26.0, UST),
            Yuz::Dinle => (320.0 + pay, SATIR as f32, UST),
            Yuz::Calis | Yuz::Bitti => (300.0, SATIR as f32, UST),
        };
        if yeni != Yuz::Gizli {
            h.yazi = None;
            h.genis = false;
        }
        if matches!(yeni, Yuz::Calis | Yuz::Bitti) {
            let olcek = h.dpi as f32 / 96.0;
            let f = font(13.5);
            let tek = app.gfx.text(&metin, f, h.dpi, 1.0e5, false).ok();
            let sigar = tek.as_ref().is_some_and(|t| t.w <= 310.0 * olcek && !metin.contains('\n'));
            if sigar || yeni == Yuz::Calis {
                let t = app.gfx.text(&metin, f, h.dpi, 300.0 * olcek, true).ok();
                let w = t.as_ref().map_or(0.0, |t| t.w / olcek);
                en = (w + if yeni == Yuz::Calis { 100.0 } else { 66.0 } + pay).clamp(170.0, 420.0);
                h.yazi = t;
            } else {
                let t = app.gfx.text(&metin, f, h.dpi, (YAZI_EN - pay) * olcek, false).ok();
                en = 440.0;
                boy = (t.as_ref().map_or(0.0, |t| t.h / olcek) + 28.0).clamp(SATIR as f32, (BOY - 20) as f32);
                h.yazi = t;
                h.genis = true;
            }
        }
        if yeni == Yuz::Gizli && !h.gosterildi {
            (en, boy, ust) = (0.0, 0.0, 0.0);
        }
        (h.en.hedef, h.boy.hedef, h.ust.hedef) = (en, boy, ust);
        if yeni != Yuz::Gizli {
            if yeni != h.yuz {
                h.yeni = Some(Instant::now());
            }
            h.metin = metin;
            h.cizildi = None;
        }
        if !h.gosterildi && yeni != Yuz::Gizli {
            h.gosterildi = true;
        }
        h.yuz = yeni;
    }
    fn sol_ust(&self, s: &Screen, x: i32) -> (i32, i32) {
        let w = px(EN, s.dpi);
        (clamp_into(x - w / 2, 0, w, 0, s.area).0, s.area.y)
    }

    fn kare(&self, app: &App, h: &mut Hal, isik: f32, dolum: f32, suren: Option<(u32, f32)>, konusma: Option<f32>) {
        let now = Instant::now();
        let dt = h.son.replace(now).map_or(0.016, |o| (now - o).as_secs_f32()).min(0.1);
        for y in [&mut h.en, &mut h.boy, &mut h.ust] {
            y.ilerle(dt);
        }
        h.isik += (isik - h.isik) * (1.0 - (-dt * 16.0).exp());
        if (h.isik - isik).abs() < 0.01 {
            h.isik = isik;
        }
        h.seviye += (suren.map_or(0.0, |s| s.1) - h.seviye) * (1.0 - (-dt * 14.0).exp());
        if h.yuz == Yuz::Gizli && h.ust.x + h.boy.x <= 0.5 {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            let ileti = h.ileti.take();
            *h = Hal { ileti, ..Hal::default() };
            return;
        }
        let t = app.ms() as f32 / 1000.0;
        let imlec = app.imlec_yeri();
        h.ifade = app.yuz.get().then(|| ifade(h, app.view() == Status::Stopped, konusma.is_some(), imlec.is_some())).flatten();
        if let Some(i) = h.ifade {
            let r = h.hap();
            let (x, y) = (h.yer.0 + r.x + px(32, h.dpi), h.yer.1 + r.y + r.h / 2);
            let uzak = |v: i32, m: i32| v as f32 / px(m, h.dpi) as f32;
            let bakis = imlec.map(|(a, b)| (uzak(a - x, 500), uzak(b - y, 500)));
            let ses = if i == Ifade::Konus { konusma.unwrap_or(0.0) } else { h.seviye };
            h.surat.ilerle(surat::Girdi { ifade: i, ses, bakis, sakin: h.sakin }, t, dt);
        }
        let durgun = matches!(h.yuz, Yuz::Cizgi | Yuz::Hap | Yuz::Bitti) && !h.oynuyor() && self.basis.get().is_none();
        let tur = h.ileti.as_ref().map(|i| i.tur);
        let durmus = app.view() == Status::Stopped;
        let hali = durgun.then_some((h.yuz, tur, durmus, app.ada_cam.get(), app.chat_mode.get(), app.izleme.get() || app.canli.get() != 0, h.isik, h.ifade));
        if hali.is_some() && h.cizildi == hali {
            return;
        }
        let (w, b) = (px(EN, h.dpi), px(BOY, h.dpi));
        if h.dib.as_ref().is_none_or(|d| (d.w, d.h) != (w, b)) {
            h.dib = Dib::new(w, b).ok();
        }
        let Some(dib) = &h.dib else { return };
        if app.gfx.paint(dib.dc, w, b, |p| ciz(app, p, h, t, dolum, suren)).is_err() {
            return;
        }
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: (h.isik.clamp(0.0, 1.0) * 255.0) as u8,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let (at, size, zero) = (POINT { x: h.yer.0, y: h.yer.1 }, SIZE { cx: w, cy: b }, POINT::default());
        unsafe {
            let _ = UpdateLayeredWindow(
                self.hwnd, None, Some(&at), Some(&size), dib.dc, Some(&zero), COLORREF(0), Some(&blend), ULW_ALPHA,
            );
            if !IsWindowVisible(self.hwnd).as_bool() {
                let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW;
                let _ = SetWindowPos(self.hwnd, HWND_TOPMOST, 0, 0, 0, 0, flags);
            }
        }
        h.cizildi = hali;
    }

    /// Fare basiliyken: yarim saniye duran basis konusmayi baslatir; birakma kacarsa bitirilir.
    fn basili_yokla(&self, app: &App) {
        let Some(mut b) = self.basis.get() else { return };
        let basili = fare_basili();
        if basili {
            b.yok = None;
        } else if b.yok.get_or_insert_with(Instant::now).elapsed() > Duration::from_millis(200) {
            // Kuyruktaki birakma iletisi once kendi isini gorsun diye beklendi; gelmedi.
            self.basis.set(None);
            self.kacti(app, b);
            return;
        }
        self.basis.set(Some(b));
        if basili && b.fiziksel && b.konus.is_none() && !b.dugme && !b.surukle && b.an.elapsed() >= Duration::from_millis(crate::sag::BEKLE_MS) {
            b.konus = Some(Instant::now());
            self.basis.set(Some(b));
            app.konusmaya_basla();
        }
    }

    fn message(&self, app: &App, msg: u32, lp: LPARAM) -> Option<isize> {
        let (x, y) = point(lp);
        match msg {
            WM_MOUSEACTIVATE => return Some(MA_NOACTIVATE as isize),
            WM_SETCURSOR => unsafe {
                if let Ok(c) = LoadCursorW(None, IDC_HAND) {
                    SetCursor(c);
                }
                return Some(1);
            },
            WM_LBUTTONDOWN => {
                if origin() == Origin::Injected {
                    return Some(0);
                }
                let dugme = self.hal.try_borrow().ok().and_then(|h| h.dugme()).is_some_and(|r| r.contains(x, y));
                let merkez = self.konum().map_or(0, |k| k.1);
                let ada = to_screen(self.hwnd, self.hal.try_borrow().map_or_else(|_| Rect::default(), |h| h.hap()));
                let fiziksel = app.physical.last().is_some_and(|p| {
                    matches!(p.kind, giris::PhysicalKind::Click { x, y } if ada.contains(x, y)) && p.at.elapsed() < Duration::from_secs(1)
                });
                let b = Basis { x: cursor().0, merkez, an: Instant::now(), fiziksel, yok: None, dugme, surukle: false, konus: None };
                self.basis.set(Some(b));
                unsafe { SetCapture(self.hwnd) };
                app.sync();
            }
            WM_MOUSEMOVE => {
                let Some(mut b) = self.basis.get().filter(|b| !b.dugme && b.konus.is_none()) else { return Some(0) };
                let dx = cursor().0 - b.x;
                let Some((s, _)) = self.konum() else { return Some(0) };
                if b.surukle || dx.abs() > px(6, s.dpi) {
                    b.surukle = true;
                    self.basis.set(Some(b));
                    if let Ok(mut h) = self.hal.try_borrow_mut() {
                        h.yer = self.sol_ust(&s, b.merkez + dx);
                    }
                    app.sync();
                }
            }
            WM_LBUTTONUP => {
                let b = self.basis.take();
                unsafe {
                    let _ = ReleaseCapture();
                }
                if let Some(b) = b {
                    self.birakildi(app, b, x, y);
                }
                app.sync();
            }
            WM_CAPTURECHANGED => {
                if let Some(b) = self.basis.take() {
                    self.kacti(app, b);
                }
            }
            WM_DPICHANGED => self.yenile(app),
            _ => return None,
        }
        Some(0)
    }
    /// Birakma iletisi gelmedi: konusma biter, suruklenen yer saklanir, dugme calismaz.
    fn kacti(&self, app: &App, b: Basis) {
        if b.konus.is_some() || b.surukle {
            self.birakildi(app, b, 0, 0);
        }
    }
    fn birakildi(&self, app: &App, b: Basis, x: i32, y: i32) {
        if let Some(k) = b.konus {
            app.emit(crate::cubuk::birakma_olayi(k.elapsed()));
        } else if b.surukle {
            let Some((s, _)) = self.konum() else { return };
            self.yer_sec(app, b.merkez + cursor().0 - b.x, s.area.y);
            self.yenile(app);
        } else if b.dugme {
            let (yuz, ustunde) =
                self.hal.try_borrow().map_or((Yuz::Gizli, false), |h| (h.yuz, h.dugme().is_some_and(|r| r.contains(x, y))));
            match yuz {
                Yuz::Dinle if ustunde => app.emit(UiEvent::MicToggle),
                Yuz::Calis if ustunde => app.request_stop(),
                _ => {}
            }
        } else if let Some(bar) = app.bar.get() {
            bar.show(app, true);
        }
    }
}
impl Drop for Ada {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

fn ciz(app: &App, p: &Pen, h: &Hal, t: f32, dolum: f32, suren: Option<(u32, f32)>) {
    let u = h.dpi as f32 / 96.0;
    let (en, boy) = (h.en.x.max(2.0) * u, h.boy.x.max(2.0) * u);
    let (x, y) = ((px(EN, h.dpi) as f32 - en) / 2.0, h.ust.x * u);
    let r = (boy / 2.0).min(if h.genis { 26.0 } else { 23.0 } * u);
    if h.yuz == Yuz::Cizgi {
        let (dinler, izler) = (app.chat_mode.get(), app.izleme.get() || app.canli.get() != 0);
        p.fill_f((x, y, en, boy), r, if dinler { MOR } else { TURKUAZ }, 0.95);
        if dinler && izler {
            p.fill_f((x + en / 2.0, y, en / 2.0, boy), r, TURKUAZ, 1.0);
        }
        return;
    }
    for i in 1..=5 {
        let g = i as f32 * 1.6 * u;
        p.fill_f((x - g, y - g + 2.0 * u, en + 2.0 * g, boy + 2.0 * g), r + g, 0, 0.035);
    }
    let cam = app.ada_cam.get();
    let soluk = if cam { SOLUK_CAM } else { SOLUK };
    if cam {
        p.cam((x, y, en, boy), r, u);
    } else {
        // Koyu zeminde de kenari secilsin.
        p.fill_f((x - 0.8 * u, y - 0.8 * u, en + 1.6 * u, boy + 1.6 * u), r + 0.8 * u, 0x2A2D38, 0.9);
        p.fill_f((x, y, en, boy), r, 0, 1.0);
    }
    let a = h.yeni.map_or(1.0, |n| ((n.elapsed().as_secs_f32() - 0.07) / 0.17).clamp(0.0, 1.0));
    let orta = y + boy / 2.0;
    let pay = if h.ifade.is_some() { YUZ_PAYI * u } else { 0.0 };
    let yuz = |yer: (f32, f32), olcek: f32| {
        if h.ifade.is_some() {
            let renk = (app.view() == Status::Stopped).then_some(KIRMIZI);
            h.surat.ciz(p, yer, u * olcek, a, renk);
        }
        h.ifade.is_some()
    };
    let solda = |y: f32| (x + (5.0 + surat::EN / 2.0) * u, y);
    let dugme = |c: Color| {
        let cx = x + en - 24.0 * u;
        p.dot((cx, orta), 14.0 * u, c, 0.22 * a);
        let k = 4.6 * u;
        p.fill_f((cx - k, orta - k, 2.0 * k, 2.0 * k), 2.2 * u, c, a);
    };
    match h.yuz {
        Yuz::Bekle => {
            let w = (en - 6.0 * u) * dolum;
            if w > 4.0 * u {
                p.fill_f((x + 3.0 * u, y + 3.0 * u, w, boy - 6.0 * u), (r - 3.0 * u).max(1.0).min(w / 2.0), MOR, 0.85);
            }
        }
        Yuz::Hap if yuz((x + en / 2.0, orta), 0.6) => {}
        Yuz::Hap => p.dot((x + en / 2.0, orta), 3.0 * u, if app.view() == Status::Stopped { KIRMIZI } else { MAVI }, 0.9 * a),
        Yuz::Dinle => {
            let sn = suren.map_or(0, |s| s.0);
            let gl = 0.5 + 0.5 * (t * 4.0).sin();
            if !yuz(solda(orta), 1.0) {
                p.dot((x + 24.0 * u, orta), (5.0 + 3.0 * gl) * u, MOR, 0.25 * a);
                p.dot((x + 24.0 * u, orta), 4.5 * u, MOR, a);
            }
            if let Ok(s) = app.gfx.text(&format!("{}:{:02}", sn / 60, sn % 60), bold(13.0), h.dpi, 80.0 * u, true) {
                p.text_a(&s, x + 40.0 * u + pay * 1.2, orta - s.h / 2.0, YAZI, a);
            }
            let (n, ad) = (17, 7.6 * u);
            let bas = x + en / 2.0 + 8.0 * u + pay * 0.7 - (n - 1) as f32 * ad / 2.0;
            for i in 0..n {
                let k = i as f32;
                let zarf = 1.0 - ((k - 8.0) / 10.5).powi(2);
                let dalga = 0.55 + 0.45 * (t * 9.0 + k * 1.25).sin() * (t * 5.3 - k * 0.7).cos();
                let b = (3.5 + 25.0 * h.seviye.clamp(0.0, 1.0).sqrt() * zarf * dalga) * u;
                let c = if i % 3 == 0 { MOR } else { MAVI };
                p.fill_f((bas + k * ad - 1.6 * u, orta - b / 2.0, 3.2 * u, b), 1.6 * u, c, a);
            }
            dugme(MOR);
        }
        Yuz::Calis => {
            let var = yuz(solda(orta), 1.0);
            for i in 0..if var { 0 } else { 8 } {
                let ac = i as f32 * std::f32::consts::TAU / 8.0;
                let iz = ((i as f32 / 8.0 - t * 1.1).rem_euclid(1.0)).powi(2);
                let c = (x + 24.0 * u + ac.cos() * 7.5 * u, orta + ac.sin() * 7.5 * u);
                p.dot(c, 1.9 * u, MAVI, (0.15 + 0.85 * iz) * a);
            }
            if let Some(s) = &h.yazi {
                p.text_a(s, x + 44.0 * u + pay, (orta - s.h / 2.0).round(), YAZI, a);
            }
            dugme(KIRMIZI);
        }
        Yuz::Bitti => {
            let c = (x + 24.0 * u, if h.genis { y + 23.0 * u } else { orta });
            let bilgi = h.ileti.as_ref().is_some_and(|i| i.tur == Tur::Bilgi);
            if yuz(solda(c.1), 1.0) {
            } else if app.view() == Status::Stopped {
                p.dot(c, 9.0 * u, KIRMIZI, 0.22 * a);
                p.fill_f((c.0 - 3.6 * u, c.1 - 3.6 * u, 7.2 * u, 7.2 * u), 2.0 * u, KIRMIZI, a);
            } else if bilgi {
                p.dot(c, 4.0 * u, MAVI, a);
            } else {
                p.dot(c, 9.5 * u, YESIL, 0.22 * a);
                if a > 0.4 {
                    p.line((c.0 - 4.0 * u, c.1 + 0.2 * u), (c.0 - 1.1 * u, c.1 + 3.2 * u), YESIL, 2.0 * u);
                    p.line((c.0 - 1.5 * u, c.1 + 3.2 * u), (c.0 + 4.4 * u, c.1 - 3.2 * u), YESIL, 2.0 * u);
                }
            }
            if let Some(s) = &h.yazi {
                let ty = if h.genis { y + 14.0 * u } else { orta - s.h / 2.0 };
                // Acilirken yazi hapin disina tasmaz.
                let kirp = Rect { x: x as i32, y: y as i32, w: en as i32, h: (boy - 6.0 * u) as i32 };
                p.clip(kirp, || p.text_a(s, x + 44.0 * u + pay, ty.round(), if bilgi { soluk } else { YAZI }, a));
            }
        }
        Yuz::Gizli | Yuz::Cizgi => {}
    }
}

pub(crate) unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    guarded(hwnd, msg, wp, lp, |a| a.ada_pencere.get().filter(|p| same(p.hwnd, hwnd)).and_then(|p| p.message(a, msg, lp)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn yuz_sirasi() {
        let g = Girdi::default();
        assert_eq!(yuz(g), Yuz::Gizli, "isi yokken gorunmez");
        assert_eq!(yuz(Girdi { hap: true, ..g }), Yuz::Hap);
        assert_eq!(yuz(Girdi { sohbet: true, hap: true, ..g }), Yuz::Cizgi);
        assert_eq!(yuz(Girdi { calis: true, ileti: Some(Tur::Sonuc), ..g }), Yuz::Bitti);
        assert_eq!(yuz(Girdi { calis: true, ileti: Some(Tur::Bilgi), ..g }), Yuz::Bitti);
        assert_eq!(yuz(Girdi { dinle: true, calis: true, ..g }), Yuz::Dinle);
        let film = Girdi { tam_ekran: true, ..g };
        assert_eq!(yuz(Girdi { calis: true, hap: true, ..film }), Yuz::Gizli);
        assert_eq!(yuz(Girdi { ileti: Some(Tur::Sonuc), sohbet: true, ..film }), Yuz::Cizgi);
        assert_eq!(yuz(Girdi { ileti: Some(Tur::Sonuc), cagrildi: true, ..film }), Yuz::Bitti);
        assert_eq!(yuz(Girdi { dinle: true, ..film }), Yuz::Dinle);
        assert_eq!(yuz(Girdi { ortulu: true, dinle: true, ..g }), Yuz::Gizli, "kart ya da sohbet acikken cekilir");
    }
    /// Gercek pencere ekranin disinda; girdi gonderilmez.
    #[test]
    fn is_olunca_gorunur_bitince_kaybolur() {
        use crate::pencere::Cmd;
        let app = crate::canli::local_app();
        app.ada.set(true);
        let a = app.ada_pencere.get().unwrap();
        let bekle = |kosul: &dyn Fn() -> bool| {
            let son = Instant::now() + Duration::from_secs(6);
            while !kosul() && Instant::now() < son {
                app.sync();
                std::thread::sleep(Duration::from_millis(8));
            }
            kosul()
        };
        let pencere = || unsafe { IsWindowVisible(a.hwnd) }.as_bool();
        let gecirgen = || unsafe { GetWindowLongW(a.hwnd, GWL_EXSTYLE) } as u32 & WS_EX_TRANSPARENT.0 != 0;
        let yuz = || a.hal.borrow().yuz;
        app.sync();
        assert!(!pencere() && !a.bekliyor() && !a.oynuyor(), "bosta pencere de zamanlayici isi de yok");
        app.handle(Cmd::Is(true));
        assert!(pencere() && yuz() == Yuz::Calis && gecirgen(), "calisirken tik arkaya gecer");
        app.handle(Cmd::Dinleme(Some((2, 0.5)), true));
        assert_eq!(yuz(), Yuz::Dinle);
        assert!(!gecirgen(), "bitirme dugmesi tiklanir");
        // Yuz ayni kalsa da rengi belirleyen durum degisince yeniden cizilir.
        let cizilen = || a.hal.borrow().cizildi;
        app.handle(Cmd::Dinleme(None, false));
        app.handle(Cmd::Is(false));
        app.chat_mode.set(true);
        assert!(bekle(&|| yuz() == Yuz::Cizgi && !a.oynuyor() && cizilen().is_some()));
        let once = cizilen();
        app.izleme.set(true);
        app.sync();
        assert!(cizilen().is_some() && cizilen() != once, "izleme cizgiye yansir");
        app.chat_mode.set(false);
        app.izleme.set(false);
        app.handle(Cmd::Is(true));
        app.handle(Cmd::Dinleme(Some((2, 0.5)), true));
        app.handle(Cmd::Dinleme(None, false));
        app.handle(Cmd::Is(false));
        app.handle(Cmd::Notify("Tamam".into()));
        assert_eq!(yuz(), Yuz::Bitti);
        assert!(!app.bar.get().unwrap().visible.get(), "eski cubuk acilmaz");
        assert!(bekle(&|| !pencere()), "sonuc kendiliginden kalkar");
        assert!(!a.bekliyor());
        app.handle(Cmd::ChatMode(true));
        assert_eq!(yuz(), Yuz::Cizgi);
        app.handle(Cmd::Dinleme(Some((0, 0.0)), false));
        assert_eq!(yuz(), Yuz::Cizgi, "surekli dinlemede sessizken acilmaz");
        app.handle(Cmd::Dinleme(None, false));
        app.handle(Cmd::Izleme(true, None));
        app.handle(Cmd::ChatMode(false));
        assert_eq!(yuz(), Yuz::Cizgi, "ekran izlenirken isaret durur");
        app.handle(Cmd::Izleme(false, None));
        assert!(bekle(&|| !pencere()));
        app.ada.set(false);
        app.handle(Cmd::Is(true));
        assert!(!pencere(), "eski gorunumde ada yok");
    }
    #[test]
    fn yuz_durumu_gosterir_kapatilinca_kalkar() {
        use crate::pencere::Cmd;
        let app = crate::canli::local_app();
        app.ada.set(true);
        let a = app.ada_pencere.get().unwrap();
        let hal = || (a.hal.borrow().ifade, a.hal.borrow().en.hedef);
        app.handle(Cmd::Is(true));
        assert_eq!(hal().0, Some(Ifade::Dusun));
        app.handle(Cmd::Dinleme(Some((1, 0.4)), true));
        assert_eq!(hal(), (Some(Ifade::Dinle), 340.0));
        app.yuz_ayarla(false);
        assert_eq!(hal(), (None, 320.0), "kapaliyken eski olcu");
        app.yuz_ayarla(true);
        app.handle(Cmd::Dinleme(None, false));
        app.handle(Cmd::Is(false));
        for (m, i) in [("Tamam", Ifade::Bitti), ("Dosya bulunamadı.", Ifade::Hata), ("Hangisi?", Ifade::Soru)] {
            app.handle(Cmd::Notify(m.into()));
            assert_eq!(hal().0, Some(i), "{m}");
        }
        let h = a.hal.borrow();
        assert_eq!(ifade(&h, false, true, false), Some(Ifade::Konus));
        assert_eq!(ifade(&h, true, false, false), Some(Ifade::Hata));
    }
    /// Gercek ada ve sohbet sayfasi ekranda gorunur; girdi gonderilmez. Islemci payini yazar.
    #[test]
    #[ignore = "ekranda gosterir"]
    fn ada_canli() {
        use crate::pencere::Cmd;
        use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
        let app = crate::canli::ekranda_app();
        let a = app.ada_pencere.get().unwrap();
        let islemci = || {
            let mut t = [FILETIME::default(); 4];
            let [a, b, c, d] = &mut t;
            unsafe { GetProcessTimes(GetCurrentProcess(), a, b, c, d) }.unwrap();
            [t[2], t[3]].iter().map(|f| (u64::from(f.dwHighDateTime) << 32 | u64::from(f.dwLowDateTime)) / 10_000).sum::<u64>()
        };
        let oynat = |ms: u64, ad: &str| {
            let (bas, once) = (Instant::now(), islemci());
            while bas.elapsed() < Duration::from_millis(ms) {
                let mut m = MSG::default();
                while unsafe { PeekMessageW(&mut m, None, 0, 0, PM_REMOVE) }.as_bool() {
                    unsafe {
                        let _ = TranslateMessage(&m);
                        DispatchMessageW(&m);
                    }
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            println!("{ad}: islemci %{:.1}", (islemci() - once) as f32 * 100.0 / ms as f32);
        };
        let pencere = |h: HWND| unsafe { IsWindowVisible(h) }.as_bool();
        let bar = app.bar.get().unwrap();
        oynat(6500, "acilis");
        assert!(!pencere(a.hwnd) && !pencere(bar.hwnd), "acilista bos ekran");
        oynat(3000, "bosta");
        app.handle(Cmd::Is(true));
        oynat(1200, "calisma acilisi");
        assert!(pencere(a.hwnd));
        oynat(3000, "calisiyor");
        app.handle(Cmd::Dinleme(Some((1, 0.6)), true));
        oynat(3000, "dinliyor");
        app.handle(Cmd::Dinleme(None, false));
        app.handle(Cmd::Is(false));
        app.handle(Cmd::Notify("Ada denemesi bitti".into()));
        oynat(5000, "sonuc");
        assert!(!pencere(a.hwnd), "sonuc kalkti");
        bar.show(&app, false);
        app.sync();
        oynat(2500, "sohbet");
        let (s, x) = a.konum().unwrap();
        let r = bar.rect();
        println!("sohbet {r:?} ekran {:?} dpi {}", s.work, s.dpi);
        assert!((r.center().0 - x).abs() <= 2 && r.y == s.work.y + px(8, s.dpi));
        assert_eq!((r.w, r.h), (px(540, s.dpi), px(410, s.dpi)), "sayfa ada boyunda");
        bar.hide();
        app.sync();
        oynat(1500, "kapandi");
        assert!(!pencere(a.hwnd) && !pencere(bar.hwnd));
        app.gorunum("cubuk", false);
        oynat(2000, "eski cubuk");
        let r = bar.rect();
        println!("eski cubuk {r:?}");
        assert!(pencere(bar.hwnd) && r.w <= px(340, s.dpi), "eski gorunume doner");
        app.gorunum("cam", false);
        oynat(3500, "cam ada, sohbet");
        assert_eq!(bar.rect().w, px(540, s.dpi));
        bar.hide();
        app.handle(Cmd::Is(true));
        app.handle(Cmd::Say("Cam görünüm deneniyor…".into()));
        oynat(3500, "cam ada, calisiyor");
        app.handle(Cmd::Is(false));
    }
    /// Kendi cizimimizi dosyaya yazar: ARAYUZ_RESIM=klasor, `--ignored`.
    #[test]
    #[ignore = "goz denetimi icin"]
    fn ada_resimleri() {
        use crate::pencere::Cmd;
        let Some(dir) = std::env::var_os("ARAYUZ_RESIM").map(std::path::PathBuf::from) else { return };
        let app = crate::canli::local_app();
        app.ada.set(true);
        app.ada_cam.set(std::env::var_os("ARAYUZ_CAM").is_some());
        let a = app.ada_pencere.get().unwrap();
        let cek = |ad: &str, kare: usize| {
            for _ in 0..kare {
                app.sync();
                std::thread::sleep(Duration::from_millis(16));
            }
            let h = a.hal.borrow();
            let d = h.dib.as_ref().unwrap();
            // Duz renk zeminde: ARAYUZ_ZEMIN (0-255).
            let zemin = std::env::var("ARAYUZ_ZEMIN").ok().and_then(|z| z.parse().ok()).unwrap_or(210u32);
            let mut out = format!("P6\n{} {}\n255\n", d.w, d.h).into_bytes();
            for p in d.pixels().chunks(4) {
                let k = 255 - u32::from(p[3]);
                out.extend([p[2], p[1], p[0]].map(|c| (u32::from(c) + zemin * k / 255).min(255) as u8));
            }
            std::fs::write(dir.join(format!("ada_{ad}.ppm")), out).unwrap();
        };
        app.handle(Cmd::Is(true));
        cek("0_acilis", 4);
        app.handle(Cmd::Say("YouTube açılıyor…".into()));
        cek("1_calis", 50);
        app.handle(Cmd::Dinleme(Some((4, 0.6)), true));
        cek("2_gecis", 5);
        cek("3_dinle", 50);
        app.handle(Cmd::Dinleme(None, false));
        app.handle(Cmd::Is(false));
        app.handle(Cmd::Notify("Mesaj gönderildi".into()));
        cek("4_bitti", 50);
        app.handle(Cmd::Notify("**Ankara'nın nüfusu** 5.910.320. Türkiye'nin ikinci büyük şehri; en kalabalık ilçesi Çankaya, onu Keçiören ve Yenimahalle izliyor. Kaynak: Vikipedi.".into()));
        cek("5_uzun", 60);
        app.handle(Cmd::Notify("Sayfa açılamadı.".into()));
        cek("5a_hata", 50);
        app.handle(Cmd::Notify("Bunu mu demek istedin?".into()));
        cek("5b_soru", 50);
        app.handle(Cmd::ChatMode(true));
        app.handle(Cmd::Say("".into()));
        cek("6_cizgi", 60);
        app.handle(Cmd::ChatMode(false));
        app.ada_hap.set(true);
        cek("7_hap", 60);
    }
    /// Belgelerdeki hareketli gorsel icin kareler (saydam, RGBA): ARAYUZ_FILM=klasor, `--ignored`.
    #[test]
    #[ignore = "belge gorseli icin"]
    fn ada_filmi() {
        use crate::pencere::Cmd;
        let Some(dir) = std::env::var_os("ARAYUZ_FILM").map(std::path::PathBuf::from) else { return };
        let app = crate::canli::local_app();
        app.ada.set(true);
        let a = app.ada_pencere.get().unwrap();
        let mut no = 0;
        let mut cek = |kare: usize, adim: &dyn Fn(usize)| {
            for i in 0..kare {
                adim(i);
                app.sync();
                std::thread::sleep(Duration::from_millis(40));
                app.sync();
                let h = a.hal.borrow();
                let Some(d) = h.dib.as_ref() else { continue };
                let mut out = format!("P7\nWIDTH {}\nHEIGHT {}\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n", d.w, d.h).into_bytes();
                d.pixels().chunks(4).for_each(|p| out.extend([p[2], p[1], p[0], p[3]]));
                std::fs::write(dir.join(format!("{no:03}.pam")), out).unwrap();
                no += 1;
            }
        };
        cek(50, &|i| app.handle(Cmd::Dinleme(Some(((i / 25) as u32, 0.35 + 0.5 * ((i as f32) * 0.9).sin().abs())), true)));
        app.handle(Cmd::Dinleme(None, false));
        app.handle(Cmd::Is(true));
        app.handle(Cmd::Say("YouTube açılıyor…".into()));
        cek(35, &|_| ());
        app.handle(Cmd::Say("Lofi aranıyor…".into()));
        cek(30, &|_| ());
        app.handle(Cmd::Is(false));
        app.handle(Cmd::Notify("Lofi çalıyor".into()));
        cek(35, &|_| ());
    }
    #[test]
    fn yay_hedefe_varir() {
        for dt in [0.004, 0.016, 0.1] {
            let mut y = Yay { x: 96.0, v: 0.0, hedef: 320.0 };
            let (mut t, mut tepe) = (0.0, 0.0f32);
            while !y.durdu() && t < 3.0 {
                y.ilerle(dt);
                tepe = tepe.max(y.x);
                t += dt;
            }
            assert!(y.durdu() && t < 1.2, "{dt}: {t}");
            assert!(tepe < 345.0, "fazla tasmaz: {tepe}");
        }
    }
    #[test]
    fn ileti_sadelesir() {
        assert_eq!(sade("## Sonuç\n\n**Ankara** `5`"), "Sonuç\nAnkara 5");
        assert!(sade(&"a".repeat(900)).ends_with("(devamı için tıkla)"));
        assert!(omur(Tur::Sonuc, 5) < Duration::from_secs(3) && omur(Tur::Sonuc, 5000) <= Duration::from_secs(16));
    }
}
