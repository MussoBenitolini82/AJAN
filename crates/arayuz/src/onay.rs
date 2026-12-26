//! Guvenlik siniri: bir basis yalniz taze FIZIKSEL girdiyle eslesirse onay sayilir.
//! Hepsi saf fonksiyon; pencere tarafi yalniz gozlemleri toplar.
//! Bekleme suresi ve "once sonuna kadar oku" kurali Opensky `controls/review.js`ten (MIT).
use giris::{PhysicalInput, PhysicalKind};
use ortak::Rect;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Kart gorundukten sonra bu sure icindeki basislar sayilmaz: yoldaki tiklama onay olmasin.
pub(crate) const SETTLE: Duration = Duration::from_millis(400);
/// Pencere iletisi fiziksel basistan en cok bu kadar sonra islenmis olabilir.
pub(crate) const FRESH: Duration = Duration::from_millis(1000);
/// Kanca zamani ile GetMessageTime arasindaki en buyuk fark.
const TICK_SLACK: u32 = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// Ileti INJECTED isaretli ya da bizim etiketimizi tasiyor.
    Injected,
    /// Fiziksel kayitta karsiligi yok.
    NoPhysical,
    Stale,
    Early,
    Outside,
    WrongWindow,
    NeedsClick,
    NotFocused,
    /// Ayrinti sonuna kadar gosterilmedi.
    Unread,
    /// Imleci dugmeye kullanici degil ajan tasidi.
    MovedByAgent,
}

/// Gosterilen kartin durumu.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Gate {
    pub hwnd: isize,
    pub shown_at: Instant,
    /// "Izin ver" dugmesi, ekran pikseli.
    pub allow: Rect,
    pub needs_click: bool,
    pub read: bool,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum Via {
    /// `under`: o noktada gercekten gorunen pencere.
    Click { x: i32, y: i32, under: isize, moved_by_agent: bool },
    Key { key: PhysicalKind, on_allow: bool },
}

/// Pencereye gelen basis iletisi.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Attempt {
    pub hwnd: isize,
    pub via: Via,
    pub tick: u32,
    pub injected: bool,
    pub now: Instant,
}

/// Ileti, son fiziksel basisin ta kendisi mi: tur, zaman damgasi ve tazelik.
fn matches(a: &Attempt, last: Option<PhysicalInput>) -> Result<PhysicalInput, Refusal> {
    if a.injected {
        return Err(Refusal::Injected);
    }
    let p = last.ok_or(Refusal::NoPhysical)?;
    let same = match (p.kind, a.via) {
        (PhysicalKind::Click { .. }, Via::Click { .. }) => true,
        (PhysicalKind::Enter | PhysicalKind::Space, Via::Key { key, .. }) => p.kind == key,
        _ => false,
    };
    if !same {
        return Err(Refusal::NoPhysical);
    }
    let gap = p.tick.wrapping_sub(a.tick);
    if gap.min(gap.wrapping_neg()) > TICK_SLACK || a.now.saturating_duration_since(p.at) > FRESH {
        return Err(Refusal::Stale);
    }
    Ok(p)
}

/// Fiziksel tiklama bu dugmeye mi yapildi. Devam ettirme dugmesi de bunu kullanir.
pub(crate) fn real_click(button: Rect, a: &Attempt, last: Option<PhysicalInput>) -> Result<PhysicalInput, Refusal> {
    let Via::Click { x, y, under, moved_by_agent } = a.via else { return Err(Refusal::NeedsClick) };
    let p = matches(a, last)?;
    let PhysicalKind::Click { x: px, y: py } = p.kind else { return Err(Refusal::NoPhysical) };
    if under != a.hwnd {
        return Err(Refusal::WrongWindow);
    }
    if !button.contains(x, y) || !button.contains(px, py) {
        return Err(Refusal::Outside);
    }
    if moved_by_agent {
        return Err(Refusal::MovedByAgent);
    }
    Ok(p)
}

/// Onay karari. Donen deger basisin sira numarasidir: birakma aninda degismemis olmali.
pub(crate) fn judge(g: &Gate, a: &Attempt, last: Option<PhysicalInput>) -> Result<u64, Refusal> {
    if a.hwnd != g.hwnd {
        return Err(Refusal::WrongWindow);
    }
    let p = match a.via {
        Via::Click { .. } => real_click(g.allow, a, last)?,
        Via::Key { on_allow, .. } => {
            let p = matches(a, last)?;
            if g.needs_click {
                return Err(Refusal::NeedsClick);
            }
            if !on_allow {
                return Err(Refusal::NotFocused);
            }
            p
        }
    };
    if p.at < g.shown_at + SETTLE {
        return Err(Refusal::Early);
    }
    if !g.read {
        return Err(Refusal::Unread);
    }
    Ok(p.seq)
}

/// Menu secimi: menu acildiktan sonra o satira fiziksel tik ya da fiziksel Enter.
pub(crate) fn real_choice(row: Option<Rect>, opened: Instant, now: Instant, last: Option<PhysicalInput>) -> bool {
    let Some(p) = last else { return false };
    if p.at <= opened || now.saturating_duration_since(p.at) > FRESH {
        return false;
    }
    match p.kind {
        PhysicalKind::Click { x, y } => row.is_some_and(|r| r.contains(x, y)),
        PhysicalKind::Enter => true,
        _ => false,
    }
}

/// Sayfadaki dugmeye az once gercekten basildi mi. Esc durdurur, hicbir seye izin vermez.
pub(crate) fn recent(last: Option<PhysicalInput>, now: Instant) -> bool {
    last.is_some_and(|p| p.kind != PhysicalKind::Escape && now.saturating_duration_since(p.at) <= Duration::from_millis(600))
}

/// Ayni anda tek onay istegi.
#[derive(Debug, Clone, Default)]
pub(crate) struct Slot(Arc<AtomicBool>);
pub(crate) struct Taken(Arc<AtomicBool>);
impl Slot {
    pub(crate) fn take(&self) -> Option<Taken> {
        self.0.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).ok().map(|_| Taken(self.0.clone()))
    }
}
impl Drop for Taken {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CARD: isize = 77;
    const ALLOW: Rect = Rect { x: 100, y: 200, w: 80, h: 30 };

    struct Case {
        gate: Gate,
        attempt: Attempt,
        last: Option<PhysicalInput>,
    }
    impl Case {
        fn judge(&self) -> Result<u64, Refusal> {
            judge(&self.gate, &self.attempt, self.last)
        }
        fn last(&mut self) -> &mut PhysicalInput {
            self.last.as_mut().unwrap()
        }
    }
    /// Gecerli bir fiziksel tiklama; her test tek bir seyi bozar.
    fn good() -> Case {
        let shown_at = Instant::now();
        let at = shown_at + Duration::from_millis(900);
        Case {
            gate: Gate { hwnd: CARD, shown_at, allow: ALLOW, needs_click: true, read: true },
            attempt: Attempt {
                hwnd: CARD,
                via: Via::Click { x: 110, y: 210, under: CARD, moved_by_agent: false },
                tick: 5000,
                injected: false,
                now: at + Duration::from_millis(5),
            },
            last: Some(PhysicalInput { kind: PhysicalKind::Click { x: 110, y: 210 }, at, tick: 5000, seq: 9 }),
        }
    }
    fn key(kind: PhysicalKind) -> Case {
        let mut c = good();
        c.gate.needs_click = false;
        c.attempt.via = Via::Key { key: kind, on_allow: true };
        c.last().kind = kind;
        c
    }

    #[test]
    fn fiziksel_tik_onaylar() {
        assert_eq!(good().judge(), Ok(9));
    }
    #[test]
    fn enjekte_tik_onaylamaz() {
        let mut c = good();
        c.attempt.injected = true;
        assert_eq!(c.judge(), Err(Refusal::Injected));
        // Isaret gorulmese bile kayitta yoksa gecmez.
        let mut c = good();
        c.last = None;
        assert_eq!(c.judge(), Err(Refusal::NoPhysical));
    }
    #[test]
    fn eski_fiziksel_tik_yeni_enjekte_tigi_aklamaz() {
        let mut c = good();
        c.attempt.tick = 5400;
        assert_eq!(c.judge(), Err(Refusal::Stale), "zaman damgasi farkli");
        let mut c = good();
        c.attempt.now += Duration::from_secs(3);
        assert_eq!(c.judge(), Err(Refusal::Stale), "gec islenen ileti");
    }
    #[test]
    fn tick_sayaci_basa_donunce_de_eslesir() {
        let mut c = good();
        c.attempt.tick = 3;
        c.last().tick = u32::MAX - 3;
        assert_eq!(c.judge(), Ok(9));
    }
    #[test]
    fn disariya_tik_onaylamaz() {
        let mut c = good();
        c.attempt.via = Via::Click { x: 99, y: 210, under: CARD, moved_by_agent: false };
        assert_eq!(c.judge(), Err(Refusal::Outside));
        // Kullanici baska yere bastiysa ileti dugmeyi gosterse de gecmez.
        let mut c = good();
        c.last().kind = PhysicalKind::Click { x: 900, y: 10 };
        assert_eq!(c.judge(), Err(Refusal::Outside));
    }
    #[test]
    fn erken_tik_onaylamaz() {
        for (ms, ok) in [(0, false), (399, false), (400, true)] {
            let mut c = good();
            let at = c.gate.shown_at + Duration::from_millis(ms);
            c.last().at = at;
            c.attempt.now = at;
            assert_eq!(c.judge().is_ok(), ok, "{ms} ms");
        }
        // Gosterimden once yapilmis basis.
        let mut c = good();
        let before = c.gate.shown_at;
        c.gate.shown_at += Duration::from_secs(1);
        c.last().at = before;
        c.attempt.now = before;
        assert_eq!(c.judge(), Err(Refusal::Early));
    }
    #[test]
    fn yanlis_pencere_onaylamaz() {
        let mut c = good();
        c.attempt.hwnd = 5;
        assert_eq!(c.judge(), Err(Refusal::WrongWindow));
        let mut c = good();
        c.attempt.via = Via::Click { x: 110, y: 210, under: 5, moved_by_agent: false };
        assert_eq!(c.judge(), Err(Refusal::WrongWindow), "ustu baska pencereyle ortulu");
    }
    #[test]
    fn imleci_ajan_tasidiysa_ya_da_metin_okunmadiysa_onaylamaz() {
        let mut c = good();
        c.attempt.via = Via::Click { x: 110, y: 210, under: CARD, moved_by_agent: true };
        assert_eq!(c.judge(), Err(Refusal::MovedByAgent));
        let mut c = good();
        c.gate.read = false;
        assert_eq!(c.judge(), Err(Refusal::Unread));
    }
    #[test]
    fn klavye_yalniz_izin_verilen_kartta_ve_odaktaki_dugmede() {
        assert_eq!(key(PhysicalKind::Enter).judge(), Ok(9));
        assert_eq!(key(PhysicalKind::Space).judge(), Ok(9));
        let mut c = key(PhysicalKind::Enter);
        c.gate.needs_click = true;
        assert_eq!(c.judge(), Err(Refusal::NeedsClick));
        let mut c = key(PhysicalKind::Enter);
        c.attempt.via = Via::Key { key: PhysicalKind::Enter, on_allow: false };
        assert_eq!(c.judge(), Err(Refusal::NotFocused));
        let mut c = key(PhysicalKind::Enter);
        c.attempt.injected = true;
        assert_eq!(c.judge(), Err(Refusal::Injected));
    }
    #[test]
    fn baska_tur_basis_eslesmez() {
        let mut c = key(PhysicalKind::Enter);
        c.last().kind = PhysicalKind::Space;
        assert_eq!(c.judge(), Err(Refusal::NoPhysical));
        let mut c = key(PhysicalKind::Other);
        assert_eq!(c.judge(), Err(Refusal::NoPhysical));
        c.last().kind = PhysicalKind::Click { x: 110, y: 210 };
        assert_eq!(c.judge(), Err(Refusal::NoPhysical), "tik, tus iletisini aklamaz");
        let mut c = good();
        c.last().kind = PhysicalKind::Enter;
        assert_eq!(c.judge(), Err(Refusal::NoPhysical), "tus, tik iletisini aklamaz");
    }
    #[test]
    fn ikinci_istek_reddedilir() {
        let s = Slot::default();
        let first = s.take();
        assert!(first.is_some() && s.clone().take().is_none());
        drop(first);
        assert!(s.take().is_some());
    }
    #[test]
    fn devam_dugmesi_de_fiziksel_tik_ister() {
        let c = good();
        assert_eq!(real_click(ALLOW, &c.attempt, c.last).map(|p| p.seq), Ok(9));
        assert_eq!(real_click(ALLOW, &c.attempt, None), Err(Refusal::NoPhysical));
        let mut a = c.attempt;
        a.injected = true;
        assert_eq!(real_click(ALLOW, &a, c.last), Err(Refusal::Injected));
        assert_eq!(real_click(Rect { x: 0, ..ALLOW }, &c.attempt, c.last), Err(Refusal::Outside));
        assert_eq!(real_click(ALLOW, &key(PhysicalKind::Enter).attempt, c.last), Err(Refusal::NeedsClick));
    }
    #[test]
    fn yeni_basis_esc_olamaz() {
        let t0 = Instant::now();
        let p = |kind| Some(PhysicalInput { kind, at: t0, tick: 0, seq: 1 });
        let ms = |n| t0 + Duration::from_millis(n);
        assert!(recent(p(PhysicalKind::Click { x: 1, y: 1 }), ms(500)) && recent(p(PhysicalKind::Enter), ms(500)));
        assert!(!recent(p(PhysicalKind::Enter), ms(601)) && !recent(None, t0));
        assert!(!recent(p(PhysicalKind::Escape), ms(10)), "durdurma basisi devam ettirmez");
    }
    #[test]
    fn menu_secimi() {
        let t0 = Instant::now();
        let now = t0 + Duration::from_millis(500);
        let p = |kind, ms| Some(PhysicalInput { kind, at: t0 + Duration::from_millis(ms), tick: 0, seq: 1 });
        let click = PhysicalKind::Click { x: 110, y: 210 };
        assert!(real_choice(Some(ALLOW), t0, now, p(click, 400)));
        assert!(real_choice(None, t0, now, p(PhysicalKind::Enter, 400)));
        assert!(!real_choice(None, t0, now, p(click, 400)), "satirin yeri bilinmiyor");
        assert!(!real_choice(Some(Rect { x: 0, ..ALLOW }), t0, now, p(click, 400)), "baska satir");
        assert!(!real_choice(Some(ALLOW), t0, now, p(click, 0)), "menuyu acan tik");
        assert!(!real_choice(Some(ALLOW), t0, now + Duration::from_secs(2), p(click, 400)));
        assert!(!real_choice(Some(ALLOW), t0, now, p(PhysicalKind::Other, 400)));
        assert!(!real_choice(Some(ALLOW), t0, now, None));
    }
}
