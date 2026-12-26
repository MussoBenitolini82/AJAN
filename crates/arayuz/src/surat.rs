//! Adanin yuzu: iki goz ve bir agiz. Ifadeler yayla birbirine gecer; ses duzeyi ve Ajan'in imleci
//! yuzu oynatir. Yalniz ada gorunurken ilerler.
use crate::cizim::{Color, Pen};
use windows::Win32::UI::WindowsAndMessaging::*;

/// Cizimin boyu (dip); yuzun ortasi (32, 23).
pub(crate) const EN: f32 = 58.0;
const OLCEK: f32 = 0.9;
const ORTA: (f32, f32) = (32.0, 23.0);
const GOZLER: [(f32, f32, Color); 2] = [(20.0, -1.0, 0x5AD4FF), (44.0, 1.0, 0xB98AFF)];
const AGIZ: Color = 0x8FB0FF;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Ifade {
    #[default]
    Duz,
    /// Is yok: gozler kapali.
    Uyku,
    Dinle,
    Dusun,
    Calis,
    Konus,
    Bitti,
    Hata,
    Soru,
}

/// Goz: r kose, w/h yari boy, c kavis, a egim, x/y bakis, b iki goz farki. Agiz: mw/mh yari boy, mc kavis.
const R: usize = 0;
const W: usize = 1;
const H: usize = 2;
const C: usize = 3;
const A: usize = 4;
const X: usize = 5;
const Y: usize = 6;
const B: usize = 7;
const MW: usize = 8;
const MH: usize = 9;
const MC: usize = 10;
type Sayilar = [f32; 11];

fn hedef(i: Ifade) -> Sayilar {
    //          r    w    h    c    a    x    y    b    mw   mh   mc
    match i {
        Ifade::Duz => [3.9, 4.3, 7.4, 0.0, 0.0, 0.0, 0.0, 0.0, 3.2, 0.0, -1.6],
        Ifade::Uyku => [1.7, 5.6, 0.0, -4.0, 0.0, 0.0, 0.0, 0.0, 2.0, 0.0, 0.0],
        Ifade::Dinle => [4.5, 5.0, 8.8, 0.0, 0.0, 0.0, 0.0, 0.0, 2.0, 0.0, 0.0],
        Ifade::Dusun => [3.9, 4.3, 6.6, 0.0, 0.0, 5.0, -4.0, 0.0, 2.4, 0.0, 0.0],
        Ifade::Calis => [3.9, 4.3, 7.0, 0.0, 0.0, 0.0, 0.0, 0.0, 3.2, 0.0, -1.4],
        Ifade::Konus => [3.9, 4.3, 7.0, 0.0, 0.0, 0.0, 0.0, 0.0, 3.0, 1.0, 0.0],
        Ifade::Bitti => [2.0, 6.4, 0.0, 9.0, 0.0, 0.0, 2.0, 0.0, 5.0, 0.0, -5.0],
        Ifade::Hata => [2.0, 5.8, 0.0, 0.0, 16.0, 0.0, 1.0, 0.0, 3.4, 0.0, 3.0],
        Ifade::Soru => [3.9, 4.3, 6.2, 0.0, 0.0, 0.0, -1.0, 2.0, 2.2, 0.0, 0.0],
    }
}

/// Bir karede yuzu belirleyenler.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Girdi {
    pub ifade: Ifade,
    /// Mikrofonun ya da Ajan'in sesinin duzeyi (0-1).
    pub ses: f32,
    /// Ajan'in imlecine dogru yon (-1..1).
    pub bakis: Option<(f32, f32)>,
    /// Windows'ta canlandirmalar kapali.
    pub sakin: bool,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Surat {
    p: Sayilar,
    v: Sayilar,
    basladi: bool,
    /// Sonraki goz kirpmanin ani (sn).
    kirp: f32,
    /// Kirpma icin goz acikligi (0-1).
    kapak: f32,
    durdu: bool,
}

impl Surat {
    pub(crate) fn ilerle(&mut self, g: Girdi, t: f32, dt: f32) {
        let mut h = hedef(g.ifade);
        let ses = g.ses.clamp(0.0, 1.0).sqrt();
        let mut canli = false;
        if let (Ifade::Calis, Some((x, y))) = (g.ifade, g.bakis) {
            h[X] = 5.5 * x.clamp(-1.0, 1.0);
            h[Y] = 4.0 * y.clamp(-1.0, 1.0);
        }
        if !g.sakin {
            match g.ifade {
                Ifade::Dinle => {
                    h[H] += 1.8 * ses - 0.6;
                    h[Y] -= 0.8 * ses;
                    canli = true;
                }
                Ifade::Konus => {
                    h[MH] = 0.2 + 3.4 * ses;
                    h[MW] = 2.4 + 0.9 * (t * 5.0).sin() * ses;
                    canli = true;
                }
                // Bir yana bakar, durur, obur yana gecer: durdugu surece hizli kare gerekmez.
                Ifade::Dusun if (t / 1.7) as i32 % 2 == 1 => h[X] = -5.0,
                _ => {}
            }
        }
        if g.sakin || !self.basladi {
            (self.p, self.v, self.kapak, self.basladi, self.durdu) = (h, Sayilar::default(), 1.0, true, true);
            self.kirp = t + 2.0;
            return;
        }
        let n = (dt / 0.004).ceil().clamp(1.0, 25.0);
        let adim = (dt / n).min(0.01);
        for _ in 0..n as i32 {
            for (i, &hedef) in h.iter().enumerate() {
                self.v[i] += ((hedef - self.p[i]) * 210.0 - self.v[i] * 21.0) * adim;
                self.p[i] += self.v[i] * adim;
            }
        }
        let oturdu = (0..h.len()).all(|i| (self.p[i] - h[i]).abs() < 0.03 && self.v[i].abs() < 0.3);
        if oturdu && !canli {
            (self.p, self.v) = (h, Sayilar::default());
        }
        // Kapali gozler kirpmaz.
        let acik = h[H] > 3.0;
        let gecen = (t - self.kirp) / 0.17;
        self.kapak = 1.0;
        if !acik || gecen > 1.0 {
            if gecen > 0.0 {
                self.kirp = t + 2.2 + 3.0 * (t * 7.13).fract();
            }
        } else if gecen > 0.0 {
            self.kapak = (1.0 - 2.0 * gecen).abs();
        }
        self.durdu = oturdu && !canli && self.kapak == 1.0;
    }
    /// Kendiliginden degismiyor: her kare cizmek gerekmez.
    pub(crate) fn durdu(&self) -> bool {
        self.durdu
    }

    /// Ortasi `orta` olan yuz; `u`: dip basina piksel. `renk` varsa butun yuz o renktedir.
    pub(crate) fn ciz(&self, p: &Pen, orta: (f32, f32), u: f32, a: f32, renk: Option<Color>) {
        let k = u * OLCEK;
        let v = &self.p;
        let (mut r, mut h) = (v[R], v[H]);
        if h > 3.0 {
            r = 1.7 + (r - 1.7) * self.kapak;
            h = r + (h - r) * self.kapak;
        }
        let r = r.max(0.5);
        let yer = |(x, y): (f32, f32)| (orta.0 + (x - ORTA.0) * k, orta.1 + (y - ORTA.1) * k);
        for (x, yon, c) in GOZLER {
            let b = if yon > 0.0 { v[B] } else { 0.0 };
            let m = (x + v[X], 17.0 + v[Y]);
            let n = bicim(m, (v[W] - r + b * 0.4).max(0.05), (h - r + b).max(0.02), v[C], v[A] * yon).map(yer);
            p.yumusak(&n, 2.0 * r * k, renk.unwrap_or(c), a);
        }
        let m = (32.0 + v[X] * 0.6, 34.0 + v[Y] * 0.4);
        let n = bicim(m, v[MW].max(0.3), v[MH].max(0.0), v[MC], 0.0).map(yer);
        p.yumusak(&n, 2.6 * k, renk.unwrap_or(AGIZ), a);
    }
}

const PARCA: usize = 8;
/// Ust ve alt kenari `c` kadar yukari kavisli, `derece` egik dortgen.
fn bicim((x, y): (f32, f32), w: f32, h: f32, c: f32, derece: f32) -> [(f32, f32); 2 * PARCA + 2] {
    let (sin, cos) = derece.to_radians().sin_cos();
    std::array::from_fn(|i| {
        let alt = i > PARCA;
        let s = if alt { (2 * PARCA + 1 - i) as f32 } else { i as f32 } / PARCA as f32;
        // Denetim noktasi ortada: ikinci dereceden egri.
        let px = w * (2.0 * s - 1.0);
        let py = (if alt { h } else { -h }) - 2.0 * s * (1.0 - s) * c;
        (x + px * cos - py * sin, y + px * sin + py * cos)
    })
}

/// Windows'ta "Canlandirma efektleri" kapatilmis mi.
pub(crate) fn sakin() -> bool {
    let mut acik = windows::Win32::Foundation::BOOL(1);
    let ok = unsafe {
        SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some((&mut acik as *mut windows::Win32::Foundation::BOOL).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0))
    };
    ok.is_ok() && !acik.as_bool()
}

/// Kisa bir ileti isin olmadigini mi soyluyor? Yalniz yuzun ifadesini secer.
pub(crate) fn olumsuz(metin: &str) -> bool {
    let ilk = metin.lines().next().unwrap_or_default();
    if ilk.chars().count() > 160 {
        return false;
    }
    let ilk = ilk.split(". ").next().unwrap_or_default().to_lowercase();
    let mut once = "";
    ilk.split(|c: char| !c.is_alphanumeric()).filter(|s| !s.is_empty()).enumerate().any(|(i, s)| {
        let iyi_yok = matches!(once, "sorun" | "hata" | "sıkıntı" | "gerek" | "engel");
        once = s;
        let kok = s.strip_suffix("um").or(s.strip_suffix('m')).unwrap_or(s);
        match s {
            "yok" => !iyi_yok,
            "komedi" => false,
            "hata" | "hatası" => i == 0 && !ilk.starts_with("hata yok"),
            "başarısız" | "değil" => true,
            _ => ["madı", "medi", "mıyor", "miyor", "muyor", "müyor"].iter().any(|e| kok.ends_with(e)),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn yurut(s: &mut Surat, g: Girdi, bas: f32, sn: f32) -> f32 {
        let mut t = bas;
        while t < bas + sn {
            t += 0.016;
            s.ilerle(g, t, 0.016);
            assert!(s.p.iter().all(|v| v.is_finite() && v.abs() < 40.0), "{:?}", s.p);
        }
        t
    }
    #[test]
    fn ifadeler_oturur_ve_durur() {
        let mut s = Surat::default();
        let mut t = 0.0;
        for i in [Ifade::Duz, Ifade::Uyku, Ifade::Bitti, Ifade::Hata, Ifade::Soru, Ifade::Calis] {
            t = yurut(&mut s, Girdi { ifade: i, ..Default::default() }, t, 1.6);
            let h = hedef(i);
            assert!((0..11).all(|k| (s.p[k] - h[k]).abs() < 0.05), "{i:?}");
        }
        let mut s = Surat::default();
        yurut(&mut s, Girdi { ifade: Ifade::Bitti, ..Default::default() }, 0.0, 6.0);
        assert!(s.durdu(), "gulumseyen yuz bosuna cizilmez");
    }
    #[test]
    fn sesle_oynar_imleci_izler() {
        let mut s = Surat::default();
        let g = |ifade, ses| Girdi { ifade, ses, ..Default::default() };
        let t = yurut(&mut s, g(Ifade::Konus, 0.0), 0.0, 1.0);
        let kapali = s.p[MH];
        let t = yurut(&mut s, g(Ifade::Konus, 0.8), t, 1.0);
        assert!(s.p[MH] > kapali + 2.0 && !s.durdu());
        let t = yurut(&mut s, g(Ifade::Dinle, 0.0), t, 1.0);
        let sessiz = s.p[H];
        let t = yurut(&mut s, g(Ifade::Dinle, 1.0), t, 1.0);
        assert!(s.p[H] > sessiz + 1.0);
        let t = yurut(&mut s, Girdi { ifade: Ifade::Calis, bakis: Some((-1.0, 1.0)), ..Default::default() }, t, 1.0);
        assert!(s.p[X] < -5.0 && s.p[Y] > 3.5);
        yurut(&mut s, Girdi { ifade: Ifade::Calis, bakis: Some((9.0, -9.0)), ..Default::default() }, t, 1.0);
        assert!((s.p[X] - 5.5).abs() < 0.1, "bakis sinirli");
    }
    #[test]
    fn goz_kirpar_sakinken_kirpmaz() {
        let kirpti = |sakin| {
            let (mut s, mut n) = (Surat::default(), 0);
            for i in 0..1000 {
                s.ilerle(Girdi { ifade: Ifade::Duz, sakin, ..Default::default() }, i as f32 * 0.016, 0.016);
                n += i32::from(s.kapak < 0.5);
            }
            n
        };
        assert!(kirpti(false) > 3);
        assert_eq!(kirpti(true), 0);
        let mut s = Surat::default();
        s.ilerle(Girdi { ifade: Ifade::Dinle, ses: 1.0, sakin: true, ..Default::default() }, 1.0, 0.016);
        assert!(s.durdu() && s.p == hedef(Ifade::Dinle), "azaltilmis harekette ses oynatmaz");
    }
    #[test]
    fn olumsuz_ileti() {
        for m in ["Sayfa açılamadı.", "Dosyayı bulamadım", "Hata: bağlantı kesildi", "Bu iş olmadı.", "Mikrofon hazır değil.", "Ayarlar kaydedilmedi: dosya bozuk.", "Hatası: x", "Site çalışmıyor", "Bulamıyorum"] {
            assert!(olumsuz(m), "{m}");
        }
        for m in ["Lofi çalıyor", "Mesaj gönderildi", "Not yazıldı. Eski dosya bulunamadı.", "", "Hatay'da hava güneşli", "Hatasız tamamlandı", "Sorun yok", "Hata yok", "Komedi filmi açıldı", "Müzik çalıyor"] {
            assert!(!olumsuz(m), "{m}");
        }
    }
}
