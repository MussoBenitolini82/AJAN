//! Kullanici nobetinin saf durum makinesi: zaman ve olaylar disaridan verilir.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GuardConfig {
    /// Iki Esc basisi arasi en uzun sure.
    pub double_esc_ms: u64,
    /// Kullanici bu kadar dokunmazsa duraklama kalkar.
    pub idle_ms: u64,
    /// Bu kadar pikselden kisa fare oynamalari sayilmaz.
    pub deadband_px: i32,
}
impl Default for GuardConfig {
    fn default() -> Self {
        Self { double_esc_ms: 600, idle_ms: 1200, deadband_px: 24 }
    }
}

/// Kancadan gelen olay. Fare dugmeleri de sanal tus koduyla gelir (VK_LBUTTON...).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Down(u8),
    Up(u8),
    Scroll,
    Move(i32, i32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Nothing,
    Pause,
    Stop,
}

const ESC: u8 = 0x1B;
/// Konusma tusu.
const SAG_CTRL: u8 = 0xA3;
/// Konusma tusu birakilinca baska dokunus yoksa bu kadar beklenir.
const KONUSMA_BOS_MS: u64 = 250;
/// Son Esc olayindan sonra bu kadar gecince "basili" bilgisi bayattir: birakma olayi
/// guvenli masaustunde kaybolmus olabilir. En uzun otomatik yineleme gecikmesi 1 sn.
const ESC_HELD_MS: u64 = 1100;
/// Kullanicinin faresi bu kadar durunca birikmis kayma silinir; titresim birikmez.
const MOVE_GAP_MS: u64 = 300;
/// Ajan beklerken (or. onay dugmesine) tiklayan el dogal olarak biraz daha oynar; bu sure icindeki
/// hareket duraklatmaz. Tik, tekerlek ve klavye yine hemen duraklatir.
const AFTER_CLICK_MS: u64 = 1800;

#[derive(Debug, Clone)]
pub struct GuardLogic {
    cfg: GuardConfig,
    last_user: u64,
    paused: bool,
    held: [u64; 4],
    esc_held: bool,
    esc_seen: u64,
    esc_tap: Option<u64>,
    /// Imlecin bilinen yeri (kimin oynattigi onemsiz).
    pos: Option<(i32, i32)>,
    /// Kullanicinin kendi hareketlerinin toplami; ajanin hareketi bunu silmez.
    drift: (i32, i32),
    moved: u64,
    /// Ajan beklerken gelen son fare tiklamasi.
    idle_click: Option<u64>,
}

impl GuardLogic {
    pub fn new(cfg: GuardConfig) -> Self {
        Self {
            cfg,
            last_user: 0,
            paused: false,
            held: [0; 4],
            esc_held: false,
            esc_seen: 0,
            esc_tap: None,
            pos: None,
            drift: (0, 0),
            moved: 0,
            idle_click: None,
        }
    }

    /// Fiziksel hareketten hemen onceki imlec. Oyunlar imleci olay uretmeden ortaya cekebilir;
    /// aradaki sicrama kullanicinin sayilmasin.
    pub(crate) fn imlec(&mut self, x: i32, y: i32) {
        self.pos = Some((x, y));
    }

    fn dokundu(&mut self, e: Event, now: u64) {
        let bas = match e {
            Event::Down(SAG_CTRL) | Event::Up(SAG_CTRL) => now.saturating_sub(self.cfg.idle_ms.saturating_sub(KONUSMA_BOS_MS)),
            _ => now,
        };
        self.last_user = self.last_user.max(bas);
    }

    /// `ours`: olay EVENT_TAG tasiyor. `active`: ajan su an gercek girdi kullaniyor.
    pub fn observe(&mut self, e: Event, ours: bool, active: bool, now: u64) -> Decision {
        if ours {
            if let Event::Move(x, y) = e {
                self.pos = Some((x, y));
            }
            return Decision::Nothing;
        }
        if let (Event::Down(1..=6) | Event::Up(1..=6), false) = (e, active) {
            self.idle_click = Some(now);
        }
        match e {
            Event::Down(vk) => {
                self.held[vk as usize / 64] |= 1 << (vk % 64);
                if vk == ESC && self.esc(now) {
                    self.last_user = now;
                    return Decision::Stop;
                }
            }
            Event::Up(vk) => {
                self.held[vk as usize / 64] &= !(1 << (vk % 64));
                if vk == ESC {
                    self.esc_held = false;
                }
                // Birakma tek basina duraklatmaz, ama bosta kalma suresini yeniden baslatir.
                self.dokundu(e, now);
                return Decision::Nothing;
            }
            Event::Scroll => {}
            Event::Move(x, y) => {
                let (px, py) = self.pos.replace((x, y)).unwrap_or((x, y));
                if now.saturating_sub(self.moved) > MOVE_GAP_MS {
                    self.drift = (0, 0);
                }
                self.moved = now;
                self.drift.0 = self.drift.0.saturating_add(x.saturating_sub(px));
                self.drift.1 = self.drift.1.saturating_add(y.saturating_sub(py));
                if !far(self.drift, self.cfg.deadband_px) {
                    return Decision::Nothing;
                }
                self.drift = (0, 0);
                if !self.paused && self.idle_click.is_some_and(|t| now.saturating_sub(t) <= AFTER_CLICK_MS) {
                    return Decision::Nothing;
                }
            }
        }
        self.dokundu(e, now);
        if !active {
            return Decision::Nothing;
        }
        self.paused = true;
        Decision::Pause
    }

    /// true: ikinci ayri basis yeterince hizli geldi.
    fn esc(&mut self, now: u64) -> bool {
        let repeat = self.esc_held && now.saturating_sub(self.esc_seen) <= ESC_HELD_MS;
        self.esc_held = true;
        self.esc_seen = now;
        if repeat {
            return false;
        }
        let double = self.esc_tap.is_some_and(|t| now.saturating_sub(t) <= self.cfg.double_esc_ms);
        self.esc_tap = if double { None } else { Some(now) };
        double
    }

    /// Ajan baslarken kullanici zaten bir sey tutuyordu: `keys` birakilana kadar duraklat.
    pub(crate) fn pause_held(&mut self, keys: impl IntoIterator<Item = u8>, now: u64) {
        for vk in keys {
            self.held[vk as usize / 64] |= 1 << (vk % 64);
        }
        self.last_user = now;
        self.paused = true;
    }
    pub(crate) fn is_paused(&self) -> bool {
        self.paused
    }

    /// Duzenli cagrilir. true: kullanici elini cekti, duraklama kaldirilabilir.
    /// `is_down` tusun gercekten basili olup olmadigini soyler (birakma olayi kacmis olabilir).
    pub fn tick(&mut self, now: u64, is_down: impl Fn(u8) -> bool) -> bool {
        if !self.paused || now.saturating_sub(self.last_user) < self.cfg.idle_ms {
            return false;
        }
        for (i, word) in self.held.iter_mut().enumerate() {
            let mut left = *word;
            while left != 0 {
                let bit = left.trailing_zeros();
                left &= left - 1;
                if !is_down((i as u32 * 64 + bit) as u8) {
                    *word &= !(1 << bit);
                }
            }
        }
        if self.held != [0; 4] {
            return false;
        }
        self.paused = false;
        true
    }
}

fn far((dx, dy): (i32, i32), limit: i32) -> bool {
    let (dx, dy, l) = (i64::from(dx), i64::from(dy), i64::from(limit));
    dx * dx + dy * dy > l * l
}

#[cfg(test)]
mod tests {
    use super::*;
    use Decision::*;
    use Event::*;

    const A: u8 = 0x41;
    fn g() -> GuardLogic {
        GuardLogic::new(GuardConfig::default())
    }

    #[test]
    fn iki_esc_durdurur_aktif_olmasa_da() {
        let mut s = g();
        assert_eq!(s.observe(Down(ESC), false, false, 1000), Nothing);
        s.observe(Up(ESC), false, false, 1050);
        assert_eq!(s.observe(Down(ESC), false, false, 1600), Stop);
    }

    #[test]
    fn gec_gelen_ikinci_esc_yeni_ilk_basistir() {
        let mut s = g();
        for (t, want) in [(1000, Pause), (1601, Pause), (2100, Stop), (2300, Pause)] {
            assert_eq!(s.observe(Down(ESC), false, true, t), want, "t={t}");
            s.observe(Up(ESC), false, true, t + 20);
        }
    }

    #[test]
    fn basili_tutulan_esc_tek_basistir() {
        let mut s = g();
        for i in 0..100 {
            assert_ne!(s.observe(Down(ESC), false, true, 1000 + i * 33), Stop);
        }
        s.observe(Up(ESC), false, true, 4300);
        assert_eq!(s.observe(Down(ESC), false, true, 4400), Pause);
        s.observe(Up(ESC), false, true, 4450);
        assert_eq!(s.observe(Down(ESC), false, true, 4600), Stop);
    }

    #[test]
    fn kacan_birakma_esc_i_kilitlemez() {
        let mut s = g();
        s.observe(Down(ESC), false, true, 1000); // Up hic gelmedi
        s.observe(Down(ESC), false, true, 5000);
        s.observe(Up(ESC), false, true, 5050);
        assert_eq!(s.observe(Down(ESC), false, true, 5200), Stop);
    }

    #[test]
    fn kendi_girdimiz_sayilmaz() {
        let mut s = g();
        for t in [0, 100, 200] {
            for e in [Down(ESC), Up(ESC), Down(A), Scroll, Move(t as i32 * 9, 0)] {
                assert_eq!(s.observe(e, true, true, t), Nothing);
            }
        }
        assert!(!s.tick(10_000, |_| false), "duraklatmadiysa kaldiracak sey de yok");
    }

    #[test]
    fn yalniz_aktifken_duraklatir() {
        let mut s = g();
        for e in [Down(A), Down(1), Scroll] {
            assert_eq!(s.observe(e, false, false, 10), Nothing);
            assert_eq!(s.observe(e, false, true, 20), Pause);
        }
        assert_eq!(s.observe(Up(A), false, true, 30), Nothing);
    }

    #[test]
    fn onay_tiklamasindan_sonraki_fare_oynamasi_duraklatmaz() {
        let mut s = g();
        s.observe(Move(0, 0), false, false, 900);
        s.observe(Down(1), false, false, 1000);
        s.observe(Up(1), false, false, 1080);
        assert_eq!(s.observe(Move(60, 0), false, true, 1200), Nothing);
        assert_eq!(s.observe(Down(A), false, true, 1250), Pause, "klavye yine hemen duraklatir");
        let mut s = g();
        s.observe(Move(0, 0), false, false, 900);
        s.observe(Down(1), false, false, 1000);
        assert_eq!(s.observe(Move(60, 0), false, true, 2900), Pause, "sure dolunca hareket duraklatir");
        // Ajan calisirken gelen tik hosgoru baslatmaz.
        let mut s = g();
        s.observe(Move(0, 0), false, true, 900);
        assert_eq!(s.observe(Down(1), false, true, 1000), Pause);
        assert_eq!(s.observe(Move(60, 0), false, true, 1100), Pause);
    }

    #[test]
    fn konusma_tusu_birakilinca_kisa_beklenir() {
        let mut s = g();
        assert_eq!(s.observe(Down(SAG_CTRL), false, true, 5000), Pause, "Ctrl basiliyken yazilan harf kisayol olur");
        assert!(!s.tick(9000, |vk| vk == SAG_CTRL), "basili tutulurken surmez");
        s.observe(Up(SAG_CTRL), false, false, 9000);
        assert!(!s.tick(9200, |_| false) && s.tick(9250, |_| false));
        // Baska dokunusun suresini kisaltmaz.
        s.observe(Down(A), false, true, 20_000);
        s.observe(Up(A), false, false, 20_010);
        s.observe(Down(SAG_CTRL), false, false, 20_020);
        s.observe(Up(SAG_CTRL), false, false, 20_100);
        assert!(!s.tick(21_200, |_| false) && s.tick(21_210, |_| false));
    }

    #[test]
    fn imleci_ortaya_ceken_oyunda_kucuk_titresim_sayilmaz() {
        let mut s = g();
        s.observe(Move(900, 500), true, true, 0);
        s.imlec(400, 300); // oyun cekti, olay gelmedi
        assert_eq!(s.observe(Move(403, 300), false, true, 10), Nothing);
        // Oyun her seferinde geri ceker; gercek itis yine toplanir.
        let mut got = Nothing;
        for i in 0..20 {
            s.imlec(400, 300);
            got = s.observe(Move(406, 300), false, true, 20 + i * 8);
            if got == Pause {
                break;
            }
        }
        assert_eq!(got, Pause);
    }

    #[test]
    fn olu_bolge() {
        let mut s = GuardLogic::new(GuardConfig { deadband_px: 8, ..GuardConfig::default() });
        s.observe(Move(100, 100), true, true, 0); // ajan fareyi buraya koydu
        assert_eq!(s.observe(Move(105, 100), false, true, 10), Nothing);
        assert_eq!(s.observe(Move(108, 100), false, true, 20), Nothing);
        assert_eq!(s.observe(Move(109, 100), false, true, 30), Pause);
        // Seyrek titresim birikmez.
        let mut s = g();
        for i in 0..50 {
            assert_eq!(s.observe(Move(i, 0), false, true, i as u64 * 1000), Nothing);
        }
        // Duran fareden gelen tek buyuk sicrama sayilir.
        assert_eq!(s.observe(Move(300, 0), false, true, 90_000), Pause);
    }

    #[test]
    fn varsayilan_olu_bolge_kucuk_titresimi_yutar() {
        let mut s = g();
        s.observe(Move(100, 100), true, true, 0);
        assert_eq!(s.observe(Move(115, 100), false, true, 10), Nothing);
        assert_eq!(s.observe(Move(130, 100), false, true, 20), Pause);
    }

    #[test]
    fn bosta_kalinca_kalkar_tus_basiliyken_kalkmaz() {
        let mut s = g();
        assert_eq!(s.observe(Down(1), false, true, 1000), Pause);
        assert!(!s.tick(2199, |_| false));
        assert!(!s.tick(5000, |vk| vk == 1), "dugme hala basili");
        s.observe(Up(1), false, true, 6000);
        assert!(!s.tick(7199, |_| false));
        assert!(s.tick(7200, |_| false));
        assert!(!s.tick(9000, |_| false), "bir kez");
        // Birakma olayi kactiysa gercek duruma bakilir.
        s.observe(Down(A), false, true, 10_000);
        assert!(s.tick(11_200, |_| false));
    }

    #[test]
    fn ajan_surukluyorken_yavas_cekis_de_duraklatir() {
        let mut s = g();
        let mut got = Nothing;
        for i in 0..10 {
            s.observe(Move(i * 10, 0), true, true, i as u64 * 12);
            got = s.observe(Move(i * 10, 5), false, true, i as u64 * 12 + 6); // her adimda 5 px asagi
            if got == Pause {
                break;
            }
        }
        assert_eq!(got, Pause);
        // Ileri geri titresim toplanmaz.
        let mut s = g();
        for i in 0..50 {
            s.observe(Move(0, 0), true, true, i * 12);
            let y = if i % 2 == 0 { 3 } else { -3 };
            assert_eq!(s.observe(Move(0, y), false, true, i * 12 + 6), Nothing);
        }
    }

    #[test]
    fn baslarken_tutulan_tus_birakilana_kadar_duraklatir() {
        let mut s = g();
        s.pause_held([0x11], 1000);
        assert!(s.is_paused() && !s.tick(5000, |vk| vk == 0x11));
        s.observe(Up(0x11), false, true, 6000);
        assert!(!s.tick(7000, |_| false) && s.tick(7200, |_| false));
    }
}
