//! Cam kenar: ekran izlenirken ya da okunurken dort kenari saran kalin, yari saydam cam cerceve.
//! Dort ince serit bir kez cizilir; sonraki karelerde yalniz ustundeki hafif yansima yurur.
//! Tiklama gecirir, odak almaz, ekran goruntulerine girmez. Gorunmezken zamanlayici calismaz.
use crate::cizim::*;
use crate::yerlesim::{screen_at, Screen};
use ortak::{Rect, Result};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::WindowsAndMessaging::{GetWindowRect, IsIconic, IsWindow};

/// 96 DPI'da camin kalinligi, ic kosenin yaricapi ve camin ekrana dusen golgesi.
const KALIN: f32 = 22.4;
const YARICAP: f32 = 21.0;
const GOLGE: f32 = 9.8;
/// Butun camin doluluk payi (kullanici tercihi: %20 daha seffaf).
const DOLULUK: f32 = 0.8;
/// Son okumadan sonra bu kadar kalir: art arda okumalarda yanip sonmez.
const KAL_MS: u64 = 2500;
const GIR_MS: f32 = 320.0;
const CIK_MS: f32 = 650.0;
/// Goruntuden dislanamiyorsa yakalama bitene dek gizli durur.
const SAKLAN_MS: u64 = 600;
/// Belirirken/sonerken ve dururken iki kare arasi.
const HIZLI_MS: u32 = 33;
const SAKIN_MS: u32 = 100;
/// Yansimanin ekrani bir kez dolasmasi.
const TUR_MS: u64 = 16_000;
/// Izlenen pencere baska ekrana tasindi mi diye bakma araligi.
const EKRAN_MS: u64 = 1000;
/// Adanin turkuazi, mavisi ve moru.
const YANSIMA: [Color; 3] = [0x38BDF8, 0x6D8BF8, 0xB77CFB];
/// `cam()` govdesinin tonlari.
const GOVDE: [Color; 3] = [0x17233B, 0x271F42, 0x14332F];

fn rgb(c: Color) -> [f32; 3] {
    [16, 8, 0].map(|s| ((c >> s) & 0xFF) as f32 / 255.0)
}
fn arasi(a: [f32; 3], b: [f32; 3], k: f32) -> [f32; 3] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * k)
}
fn yumusak(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Ekrana gore olculer (piksel).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Olcu {
    w: i32,
    h: i32,
    dpi: u32,
}
impl Olcu {
    /// Seridin eni: cam, ic kosenin tasan parcasi ve golge.
    fn derin(&self) -> i32 {
        let d = pxf(KALIN + 0.3 * YARICAP + GOLGE, self.dpi).ceil() as i32;
        d.min(self.w / 2).min(self.h / 2).max(1)
    }
    /// Ust, alt, sol, sag; ust uste binmez.
    fn seritler(&self) -> [Rect; 4] {
        let (w, h, d) = (self.w, self.h, self.derin());
        let yan = (h - 2 * d).max(0);
        [
            Rect { x: 0, y: 0, w, h: d },
            Rect { x: 0, y: h - d, w, h: d },
            Rect { x: 0, y: d, w: d, h: yan },
            Rect { x: w - d, y: d, w: d, h: yan },
        ]
    }
    /// Camin bir pikseli: on carpimli RGBA ve yansimanin gucu.
    fn cam(&self, x: i32, y: i32) -> ([f32; 4], f32) {
        let (w, h) = (self.w as f32, self.h as f32);
        let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
        let p = |v| pxf(v, self.dpi);
        let (kalin, yaricap) = (p(KALIN), p(YARICAP));
        // Ic bosluga uzaklik: eksi bosluk, arti cam.
        let q = |v: f32, boy: f32| (v - boy / 2.0).abs() - (boy / 2.0 - kalin - yaricap);
        let (qx, qy) = (q(x, w), q(y, h));
        let u = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - yaricap;
        let dis = x.min(y).min(w - x).min(h - y);

        let mut r = [0.0f32; 4];
        let mut ustune = |c: [f32; 3], a: f32| {
            let a = a.clamp(0.0, 1.0);
            for i in 0..3 {
                r[i] = r[i] * (1.0 - a) + c[i] * a;
            }
            r[3] = r[3] * (1.0 - a) + a;
        };
        let lacivert = rgb(0x0A1022);
        let kapla = (u + 0.5).clamp(0.0, 1.0);
        if kapla < 1.0 {
            let k = (1.0 + u / p(GOLGE)).clamp(0.0, 1.0);
            ustune(lacivert, 0.30 * k * k * (1.0 - kapla));
        }
        if kapla <= 0.0 {
            return (r.map(|v| v * DOLULUK), 0.0);
        }
        let kosegen = (x / w + y / h) / 2.0;
        let ton = if kosegen < 0.55 {
            arasi(rgb(GOVDE[0]), rgb(GOVDE[1]), kosegen / 0.55)
        } else {
            arasi(rgb(GOVDE[1]), rgb(GOVDE[2]), (kosegen - 0.55) / 0.45)
        };
        let beyaz = [1.0; 3];
        let tumsek = |orta: f32, en: f32| (-((u - orta) / en).powi(2)).exp();
        ustune(ton, 0.38 * kapla);
        ustune(beyaz, 0.10 * kapla);
        // Kalin cam hissi: ic kenarin ardinda koyu, onunde kirilan isik kusagi.
        ustune(lacivert, 0.20 * tumsek(0.52 * kalin, 0.20 * kalin) * kapla);
        ustune(beyaz, 0.24 * tumsek(0.17 * kalin, 0.10 * kalin) * kapla);
        ustune(beyaz, 0.34 * (-dis / (0.17 * kalin)).exp() * kapla);
        // Isik sol ustten gelir, sag altta yansir.
        let parlak = 0.62 + 0.38 * (2.0 * kosegen - 1.0).abs();
        let cizgi = (p(1.6) - u + 0.5).clamp(0.0, 1.0) * kapla;
        ustune(beyaz, 0.88 * parlak * cizgi);
        let t = (u / kalin).clamp(0.0, 1.0);
        let guc = kapla * (0.35 + 0.65 * (std::f32::consts::PI * t).sin()) * (1.0 - 0.6 * cizgi);
        (r.map(|v| v * DOLULUK), guc * DOLULUK)
    }
}

/// Bir kez hesaplanan serit.
struct Serit {
    r: Rect,
    /// On carpimli BGRA.
    taban: Vec<u8>,
    /// Yansimanin pikseldeki gucu.
    guc: Vec<u8>,
}
impl Serit {
    fn new(o: &Olcu, r: Rect) -> Self {
        let n = (r.w * r.h) as usize;
        let (mut taban, mut guc) = (Vec::with_capacity(n * 4), Vec::with_capacity(n));
        let bayt = |v: f32| (v * 255.0 + 0.5) as u8;
        for y in r.y..r.y + r.h {
            for x in r.x..r.x + r.w {
                let (c, g) = o.cam(x, y);
                taban.extend([c[2], c[1], c[0], c[3]].map(bayt));
                guc.push(bayt(g));
            }
        }
        Self { r, taban, guc }
    }
    /// Yansimayi tabanin ustune yazar; `faz` 0-1, bir tam tur.
    fn yaz(&self, o: &Olcu, faz: f32, hedef: &mut [u8]) {
        let yatay = self.r.w >= self.r.h;
        let boy = if yatay { self.r.w } else { self.r.h };
        // Kenar boyunca renk: on carpimli BGRA. Saat yonunde tek yol, kose gecisi sureklidir.
        let renk: Vec<[u32; 4]> = (0..boy).map(|i| yansima(self.yol(o, i) - faz)).collect();
        // 16 bit kesirle: bolme yok, derleyici vektorlestirir. `g` 0-256.
        let karistir = |c: &[u32; 4], (d, (t, g)): (&mut [u8; 4], (&[u8; 4], &u8))| {
            let g = u32::from(*g) + u32::from(*g >> 7);
            let kalan = 65536 - c[3] * g;
            for i in 0..4 {
                d[i] = ((u32::from(t[i]) * kalan + ((c[i] * g) << 8) + 32768) >> 16) as u8;
            }
        };
        let w = self.r.w as usize;
        let satirlar = hedef.chunks_exact_mut(w * 4).zip(self.taban.chunks_exact(w * 4)).zip(self.guc.chunks_exact(w));
        for (y, ((d, t), g)) in satirlar.enumerate() {
            let p = d.as_chunks_mut::<4>().0.iter_mut().zip(t.as_chunks::<4>().0.iter().zip(g));
            if yatay {
                // Golge satirinda yansima yoktur; taban `kur`da yazildi.
                if g.iter().all(|g| *g == 0) {
                    continue;
                }
                p.zip(&renk).for_each(|(p, c)| karistir(c, p));
            } else {
                let c = renk[y];
                p.for_each(|p| karistir(&c, p));
            }
        }
    }
    /// Seridin `i`. pikselinin cevredeki yeri (0-1), sol ustten saat yonunde.
    fn yol(&self, o: &Olcu, i: i32) -> f32 {
        let (w, h) = (o.w, o.h);
        let s = match (self.r.w >= self.r.h, self.r.x == 0 && self.r.y == 0, self.r.x == 0) {
            (true, true, _) => i,
            (true, false, _) => w + h + (w - i),
            (false, _, false) => w + self.r.y + i,
            (false, _, true) => 2 * w + h + (h - self.r.y - i),
        };
        s as f32 / (2 * (w + h)) as f32
    }
}
/// Dort serit ayri cekirdeklerde: 4K ekranda arayuz takilmasin.
fn seritle(o: &Olcu) -> Vec<Serit> {
    std::thread::scope(|s| {
        let isler: Vec<_> = o.seritler().into_iter().filter(|r| !r.is_empty()).map(|r| s.spawn(move || Serit::new(o, r))).collect();
        isler.into_iter().filter_map(|i| i.join().ok()).collect()
    })
}
/// Cevredeki yere gore yansima: ikisi karsilikli gezen genis parlaklik, arada cok hafif renk.
fn yansima(yer: f32) -> [u32; 4] {
    let yer = yer.rem_euclid(1.0);
    let dalga = 0.5 + 0.5 * (yer * 2.0 * std::f32::consts::TAU).cos();
    let a = 0.08 + 0.24 * dalga * dalga;
    let k = yer * 3.0;
    let c = arasi(rgb(YANSIMA[k as usize % 3]), rgb(YANSIMA[(k as usize + 1) % 3]), yumusak(k.fract()));
    let b = |v: f32| (v * a * 255.0 + 0.5) as u32;
    [b(c[2]), b(c[1]), b(c[0]), (a * 255.0 + 0.5) as u32]
}

/// Ne zaman ve ne kadar gorunecegi; zaman ms olarak disaridan gelir.
#[derive(Debug, Clone, Copy, Default)]
struct Akis {
    acik: bool,
    izleme: bool,
    bakis: Option<u64>,
    /// Bu ana dek gorunmez.
    saklan: u64,
    hedef: bool,
    /// Son yon degisimindeki saydamlik ve ani.
    bas: f32,
    an: u64,
}
impl Akis {
    fn istenen(&self, t: u64) -> bool {
        self.acik && t >= self.saklan && (self.izleme || self.bakis.is_some_and(|b| t.saturating_sub(b) < KAL_MS))
    }
    fn alfa(&self, t: u64) -> f32 {
        let gecen = t.saturating_sub(self.an) as f32;
        if self.hedef {
            self.bas + (1.0 - self.bas) * yumusak(gecen / GIR_MS)
        } else {
            self.bas * (1.0 - yumusak(gecen / CIK_MS))
        }
    }
    /// Saydamlik; yon degistiyse oldugu yerden doner.
    fn adim(&mut self, t: u64) -> f32 {
        let ister = self.istenen(t);
        if ister != self.hedef {
            (self.bas, self.an) = (self.alfa(t), t);
            self.hedef = ister;
        }
        self.alfa(t)
    }
    /// Aninda kaybolur.
    fn sil(&mut self, t: u64) {
        (self.hedef, self.bas, self.an) = (false, 0.0, t);
    }
    /// Sonraki kareye kadar beklenecek sure; None: yapacak is yok.
    fn bekle(&self, t: u64, alfa: f32) -> Option<u32> {
        if self.hedef {
            Some(if alfa < 1.0 { HIZLI_MS } else { SAKIN_MS })
        } else if alfa > 0.0 || self.istenen(t) {
            Some(HIZLI_MS)
        } else {
            // Yakalama icin gizlendiyse izleme surdukce geri gelir.
            (self.acik && self.izleme).then_some(SAKIN_MS)
        }
    }
}

pub(crate) struct Kenar {
    akis: Akis,
    katman: [Layer; 4],
    serit: Vec<Serit>,
    olcu: Option<Olcu>,
    /// Gosterildigi ekran.
    ekran: Option<Screen>,
    ekran_ani: u64,
    /// Bakilan yer.
    yer: Option<Rect>,
    /// Izlenen pencere; None: ondeki.
    pencere: Option<isize>,
}
impl Kenar {
    pub(crate) fn new(class: PCWSTR, acik: bool) -> Result<Self> {
        Ok(Self {
            akis: Akis { acik, ..Akis::default() },
            katman: [Layer::new(class)?, Layer::new(class)?, Layer::new(class)?, Layer::new(class)?],
            serit: Vec::new(),
            olcu: None,
            ekran: None,
            ekran_ani: 0,
            yer: None,
            pencere: None,
        })
    }
    pub(crate) fn excluded(&self) -> bool {
        self.katman.iter().all(|k| k.excluded)
    }
    pub(crate) fn ayarla(&mut self, acik: bool) {
        self.akis.acik = acik;
    }
    pub(crate) fn izle(&mut self, on: bool, pencere: Option<isize>) {
        self.akis.izleme = on;
        self.pencere = pencere.filter(|_| on);
        if on {
            self.yer = None;
        }
    }
    /// Ekran okunuyor. Goruntuden dislanamiyorsa gosterilmez, gorunuyorsa kalkar.
    pub(crate) fn bak(&mut self, yer: Rect, t: u64) {
        if self.excluded() {
            let (x, y) = yer.center();
            if self.ekran.is_some_and(|e| !e.area.contains(x, y)) {
                self.ekran_ani = 0;
            }
            self.yer = Some(yer);
            self.akis.bakis = Some(t);
        } else {
            self.akis.saklan = t + SAKLAN_MS;
            self.gizle(t);
        }
    }
    /// Durdurma: beklemeden kalkar.
    pub(crate) fn kapat(&mut self, t: u64) {
        self.akis.izleme = false;
        self.akis.bakis = None;
        self.gizle(t);
    }
    fn gizle(&mut self, t: u64) {
        self.akis.sil(t);
        self.katman.iter_mut().for_each(Layer::hide);
        self.ekran = None;
    }
    /// Ekran duzeni ya da olcegi degisti.
    pub(crate) fn yenile(&mut self) {
        self.ekran_ani = 0;
    }

    fn hangi_ekran(&self, ondeki: Option<HWND>) -> Option<Screen> {
        let pencere = |h: HWND| unsafe {
            let mut r = RECT::default();
            let var = IsWindow(h).as_bool() && !IsIconic(h).as_bool() && GetWindowRect(h, &mut r).is_ok();
            var.then(|| from_win(r))
        };
        let izlenen = || match self.pencere {
            Some(h) => pencere(HWND(h as _)),
            None => ondeki.and_then(pencere),
        };
        // Is sirasinda bakilan yer izlenenden onceliklidir.
        let r = self.yer.or_else(izlenen);
        let (x, y) = match (r, self.ekran) {
            (Some(r), _) => r.center(),
            (None, Some(s)) => s.area.center(),
            (None, None) => cursor(),
        };
        screen_at(&screens(), x, y)
    }

    /// Bir kare cizer; donen: sonraki kareye dek ms, None: is yok. `alt`: hemen altinda kalacagi pencere.
    pub(crate) fn kare(&mut self, t: u64, ondeki: Option<HWND>, alt: Option<HWND>) -> Option<u32> {
        if self.akis.bakis.is_some_and(|b| t.saturating_sub(b) >= KAL_MS) {
            self.akis.bakis = None;
            if self.akis.izleme {
                self.yer = None;
            }
        }
        let mut alfa = self.akis.adim(t);
        if self.akis.hedef && (self.ekran.is_none() || t.saturating_sub(self.ekran_ani) >= EKRAN_MS || self.ekran_ani == 0) {
            self.ekran_ani = t.max(1);
            let Some(yeni) = self.hangi_ekran(ondeki) else { return Some(EKRAN_MS as u32) };
            if self.ekran != Some(yeni) {
                // Obur ekranda yeniden belirir.
                self.akis.sil(t);
                self.katman.iter_mut().for_each(Layer::hide);
                alfa = self.akis.adim(t);
                if self.kur(yeni).is_err() {
                    self.gizle(t);
                    return None;
                }
            }
        }
        if !self.akis.hedef && alfa <= 0.0 {
            if self.ekran.is_some() {
                self.gizle(t);
            }
            return self.akis.bekle(t, 0.0);
        }
        if let (Some(o), Some(e)) = (self.olcu, self.ekran) {
            let faz = (t % TUR_MS) as f32 / TUR_MS as f32;
            for (k, s) in self.katman.iter_mut().zip(&self.serit) {
                if let Some(p) = k.piksel() {
                    s.yaz(&o, faz, p);
                }
                k.show(e.area.x + s.r.x, e.area.y + s.r.y, alfa, alt);
            }
        }
        self.akis.bekle(t, alfa)
    }
    fn kur(&mut self, e: Screen) -> Result<()> {
        let o = Olcu { w: e.area.w, h: e.area.h, dpi: e.dpi };
        if self.olcu != Some(o) {
            self.serit = seritle(&o);
            self.olcu = Some(o);
        }
        for (k, s) in self.katman.iter_mut().zip(&self.serit) {
            let mut d = Dib::new(s.r.w, s.r.h)?;
            d.pixels_mut().copy_from_slice(&s.taban);
            k.set(d);
        }
        self.ekran = Some(e);
        Ok(())
    }
}

#[cfg(test)]
#[path = "kenar_testler.rs"]
mod testler;
