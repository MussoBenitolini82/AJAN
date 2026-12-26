//! Kancalarin sag olup olmadigini anlayan saf mantik. Windows iki kancadan yalniz birini
//! sessizce kaldirabilir; Esc ve fare bu yuzden kancadan bagimsiz da yoklanir.

/// Windows'un gordugu ama kancanin gormedigi girdi icin pay.
const SLACK_MS: u32 = 100;
/// Esc disindaki suphelerde iki kurulum arasi en az sure.
const REINSTALL_MS: u32 = 1000;

/// Bir yoklamada Windows'tan okunanlar. Kanca, tusun durumu degismeden ONCE cagrilir ve yoklama
/// ayni parcaciktadir: burada gorunen basisi saglam kanca mutlaka daha once gormustur.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Probe {
    pub now: u32,
    pub last_input: Option<u32>,
    pub cursor: Option<(i32, i32)>,
    pub esc_down: bool,
    /// Onceki yoklamadan beri basildi (GetAsyncKeyState dusuk biti).
    pub esc_since: bool,
    /// Ajanin son Esc gonderimi.
    pub own_esc: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Health {
    pub reinstall: bool,
    /// Kancanin kacirdigi kullanici Esc basisi ve birakmasi.
    pub esc_pressed: bool,
    pub esc_released: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct Liveness {
    /// Kancanin gordugu en yeni olayin zamani.
    seen: u32,
    /// Son yoklamadan beri kancaya gelenler.
    any: bool,
    mouse: bool,
    esc: bool,
    esc_down: bool,
    cursor: Option<(i32, i32)>,
    late: bool,
    blind_move: bool,
    polled: u32,
    installed: u32,
}

impl Liveness {
    pub(crate) fn new(now: u32, esc_down: bool) -> Self {
        Self {
            seen: now,
            any: false,
            mouse: false,
            esc: false,
            esc_down,
            cursor: None,
            late: false,
            blind_move: false,
            polled: now,
            installed: now,
        }
    }

    /// Kancadan gecen her olay. `tick` olayin kendi zamani (LASTINPUTINFO ile ayni saat).
    pub(crate) fn event(&mut self, mouse: bool, tick: u32, now: u32) {
        // Enjekte olay gelecekten zaman tasiyabilir; `now` ile sinirlanir.
        let tick = if after(tick, now) > 0 { now } else { tick };
        if after(tick, self.seen) > 0 {
            self.seen = tick;
        }
        self.any = true;
        self.mouse |= mouse;
    }

    pub(crate) fn esc(&mut self, down: bool) {
        self.esc = true;
        self.esc_down = down;
    }

    pub(crate) fn poll(&mut self, p: Probe) -> Health {
        let missed = !self.esc && !self.esc_down && (p.esc_down || p.esc_since);
        let missed_up = !self.esc && self.esc_down && !p.esc_down;
        let ours = p.own_esc.is_some_and(|t| after(t, self.polled.wrapping_sub(SLACK_MS)) >= 0);
        // Tek gozlem, yolda olan bir olay olabilir; iki ardisik yoklama gerekir.
        let late = !self.any && p.last_input.is_some_and(|t| after(t, self.seen) > SLACK_MS as i32);
        let blind_move = !self.mouse && matches!((self.cursor, p.cursor), (Some(a), Some(b)) if a != b);
        let suspect = (late && self.late) || (blind_move && self.blind_move);
        let reinstall = missed || (suspect && after(p.now, self.installed) > REINSTALL_MS as i32);
        if reinstall {
            self.installed = p.now;
            self.seen = p.last_input.unwrap_or(p.now);
        }
        let esc = self.esc;
        (self.any, self.mouse, self.esc) = (false, false, false);
        (self.late, self.blind_move) = (late && !reinstall, blind_move && !reinstall);
        // Basis ayni aralikta goruldu, birakis gorulmedi: olay yoldaysa gelir, gelmezse sonraki yoklama bildirir.
        let bekleyen = esc && self.esc_down;
        (self.esc_down, self.cursor, self.polled) = (p.esc_down || bekleyen, p.cursor, p.now);
        Health {
            reinstall,
            esc_pressed: missed && !ours,
            esc_released: !ours && (missed_up || (missed && !p.esc_down)),
        }
    }
}

/// a, b'den ne kadar sonra (49 gunluk sayac donusune dayanikli).
fn after(a: u32, b: u32) -> i32 {
    a.wrapping_sub(b) as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(now: u32) -> Probe {
        Probe { now, last_input: Some(now), ..Default::default() }
    }
    const OK: Health = Health { reinstall: false, esc_pressed: false, esc_released: false };

    #[test]
    fn klavye_kancasi_olu_fare_canliyken_esc_gorulur() {
        let mut l = Liveness::new(0, false);
        l.event(true, 30, 30);
        let h = l.poll(Probe { esc_down: true, ..at(30) });
        assert_eq!(h, Health { reinstall: true, esc_pressed: true, esc_released: false });
        l.event(true, 60, 60);
        assert_eq!(l.poll(Probe { esc_down: true, esc_since: true, ..at(60) }), OK, "basili tutma");
        assert_eq!(l.poll(at(90)), Health { esc_released: true, ..OK });
        // Iki yoklama arasina sigan kisa basis.
        let h = l.poll(Probe { esc_since: true, ..at(120) });
        assert_eq!(h, Health { reinstall: true, esc_pressed: true, esc_released: true });
    }

    #[test]
    fn saglam_kancada_esc_iki_kez_sayilmaz() {
        let mut l = Liveness::new(0, false);
        l.esc(true);
        assert_eq!(l.poll(Probe { esc_down: true, esc_since: true, ..at(30) }), OK);
        l.esc(false);
        assert_eq!(l.poll(at(60)), OK);
        l.esc(true);
        l.esc(false);
        assert_eq!(l.poll(Probe { esc_since: true, ..at(90) }), OK);
    }

    #[test]
    fn kancanin_kacirdigi_esc_birakisi_sonraki_yoklamada_gorulur() {
        let mut l = Liveness::new(0, false);
        l.esc(true);
        assert_eq!(l.poll(at(30)), OK, "olay yolda olabilir");
        assert_eq!(l.poll(at(60)), Health { esc_released: true, ..OK });
        assert_eq!(l.poll(at(90)), OK);
    }

    #[test]
    fn ajanin_esc_si_kullanici_sayilmaz_ama_olu_kancayi_gosterir() {
        let mut l = Liveness::new(1000, false);
        let own = |now| Probe { own_esc: Some(1010), ..at(now) };
        assert_eq!(l.poll(Probe { esc_since: true, ..own(1030) }), Health { reinstall: true, ..OK });
        l.poll(own(1150));
        // Eski ajan Esc'si sonraki kullanici Esc'sini gizlemez.
        assert!(l.poll(Probe { esc_down: true, ..own(1200) }).esc_pressed);
    }

    #[test]
    fn olu_fare_kancasi_klavye_canliyken_anlasilir() {
        for (mouse, want) in [(false, vec![34]), (true, vec![])] {
            let mut l = Liveness::new(0, false);
            let mut found = vec![];
            for i in 1..=50u32 {
                l.event(mouse, i * 30, i * 30);
                let h = l.poll(Probe { cursor: Some((i as i32, 0)), ..at(i * 30) });
                found.extend(h.reinstall.then_some(i));
            }
            assert_eq!(found, want, "fare kancasi canli: {mouse}");
        }
    }

    #[test]
    fn gorulmeyen_son_girdi_yeni_girdi_beklemeden_anlasilir() {
        // Sayac donusu boyunca: son girdi 500 ms'de, kanca onu hic gormedi.
        let t0 = u32::MAX - 200;
        let mut l = Liveness::new(t0.wrapping_sub(5000), false);
        l.event(false, t0, t0);
        let p = |d: u32, last: u32| Probe {
            now: t0.wrapping_add(d),
            last_input: Some(t0.wrapping_add(last)),
            ..Default::default()
        };
        assert_eq!(l.poll(p(400, 0)), OK);
        assert_eq!(l.poll(p(520, 500)), OK, "yolda olabilir");
        assert!(l.poll(p(550, 500)).reinstall);
        assert_eq!(l.poll(p(3000, 500)), OK, "ayni girdi icin yeniden kurulmaz");
        assert_eq!(l.poll(p(3030, 500)), OK);
    }
}
