//! Sag Ctrl: tek basina tutulunca konusma, iki kez basilinca surekli dinleme. Saf durum makinesi;
//! zaman (ms) ve olaylar disaridan verilir.

/// Bu kadar tek basina tutulunca dinleme baslar.
pub(crate) const BEKLE_MS: u64 = 500;
/// Iki basis arasi en uzun sure.
const CIFT_MS: u64 = 400;
/// Bundan uzun basis cift basmanin parcasi sayilmaz.
const TIK_MS: u64 = 300;
/// Dinleme basladiktan sonra bu sure icinde gelen tus, kisayolun gec kalan ikinci tusudur.
const GEC_MS: u64 = 1000;
/// Gosterge bu kadar beklenince cikar: hizli kisayollarda ekran kipirdamaz.
const GORUN_MS: u64 = 110;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Istek {
    Yok,
    Basla,
    /// Baslayan dinlemeyi at.
    Vazgec,
    /// Dinlerken birakildi; dinleme basladiktan sonra gecen ms.
    Birak(u64),
    Cift,
}

#[derive(Debug, Default)]
pub(crate) struct SagCtrl {
    bas: Option<u64>,
    dinle: Option<u64>,
    boz: bool,
    tik: Option<u64>,
}
impl SagCtrl {
    pub(crate) fn bas(&mut self, t: u64) {
        if self.bas.is_none() {
            *self = Self { bas: Some(t), dinle: None, boz: false, tik: self.tik };
        }
    }
    pub(crate) fn birak(&mut self, t: u64) -> Istek {
        let Some(b) = self.bas.take() else { return Istek::Yok };
        if let Some(d) = self.dinle.take() {
            self.tik = None;
            return Istek::Birak(t.saturating_sub(d));
        }
        if self.boz || t.saturating_sub(b) > TIK_MS {
            self.tik = None;
            return Istek::Yok;
        }
        if self.tik.take().is_some_and(|o| b.saturating_sub(o) <= CIFT_MS) {
            return Istek::Cift;
        }
        self.tik = Some(t);
        Istek::Yok
    }
    /// Baska tus, fare dugmesi ya da tekerlek.
    pub(crate) fn boz(&mut self, t: u64) -> Istek {
        self.tik = None;
        self.boz = true;
        match self.dinle {
            Some(d) if t.saturating_sub(d) < GEC_MS => {
                self.dinle = None;
                Istek::Vazgec
            }
            _ => Istek::Yok,
        }
    }
    pub(crate) fn zaman(&mut self, t: u64) -> Istek {
        match self.bas {
            Some(b) if !self.boz && self.dinle.is_none() && t.saturating_sub(b) >= BEKLE_MS => {
                self.dinle = Some(t);
                self.tik = None;
                Istek::Basla
            }
            _ => Istek::Yok,
        }
    }
    pub(crate) fn basili(&self) -> bool {
        self.bas.is_some()
    }
    /// Birakma olayi kacmis olabilir mi diye sorulabilir. Kanca, tusun durumu guncellenmeden once
    /// haber verir: yeni basis hemen sorulursa birakilmis gorunur.
    pub(crate) fn sorulur(&self, t: u64) -> bool {
        self.bas.is_some_and(|b| t.saturating_sub(b) >= 150)
    }
    /// Beklerken dolan gosterge (0-1).
    pub(crate) fn dolum(&self, t: u64) -> Option<f32> {
        let gecen = t.saturating_sub(self.bas.filter(|_| !self.boz && self.dinle.is_none())?);
        (gecen >= GORUN_MS).then(|| ((gecen - GORUN_MS) as f32 / (BEKLE_MS - GORUN_MS) as f32).min(1.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tutunca_dinler_birakinca_biter() {
        let mut s = SagCtrl::default();
        s.bas(1000);
        assert_eq!(s.zaman(1499), Istek::Yok);
        assert!(!s.sorulur(1010) && s.sorulur(1200));
        assert!(s.dolum(1050).is_none() && s.dolum(1400).is_some());
        assert_eq!(s.zaman(1500), Istek::Basla);
        assert_eq!(s.zaman(1600), Istek::Yok, "bir kez baslar");
        assert_eq!(s.boz(4000), Istek::Yok, "konusurken basilan tus dinlemeyi atmaz");
        assert_eq!(s.birak(4500), Istek::Birak(3000));
        assert_eq!(s.birak(4600), Istek::Yok);
    }
    #[test]
    fn kisayol_tetiklemez() {
        let mut s = SagCtrl::default();
        s.bas(0);
        assert_eq!(s.boz(200), Istek::Yok);
        assert_eq!(s.zaman(900), Istek::Yok);
        assert_eq!(s.birak(950), Istek::Yok);
        // Ctrl+C, Ctrl+V: iki kisa basis cift sayilmaz.
        for t in [1000, 1200] {
            s.bas(t);
            s.boz(t + 40);
            assert_eq!(s.birak(t + 80), Istek::Yok);
        }
        // Yavas kisayol: dinleme basladiysa atilir.
        s.bas(3000);
        assert_eq!(s.zaman(3500), Istek::Basla);
        assert_eq!(s.boz(3700), Istek::Vazgec);
        assert_eq!(s.birak(3800), Istek::Yok);
    }
    #[test]
    fn cift_basis() {
        let mut s = SagCtrl::default();
        let mut tik = |b: u64, u: u64| {
            s.bas(b);
            s.birak(u)
        };
        assert_eq!(tik(0, 80), Istek::Yok);
        assert_eq!(tik(200, 280), Istek::Cift);
        assert_eq!(tik(400, 480), Istek::Yok, "ucuncu basis yeni sayilir");
        assert_eq!(tik(2000, 2080), Istek::Yok, "arasi uzun");
        assert_eq!(tik(2300, 2900), Istek::Yok, "uzun basis");
        s.bas(5000);
        s.birak(5050);
        s.boz(5100);
        s.bas(5200);
        assert_eq!(s.birak(5250), Istek::Yok, "araya tus girdi");
    }
}
