//! Oge listesinin suresi. Cogu pencere FAST icinde biter; bitmeyene bir kez uzun sure verilir ve
//! sonuc hatirlanir: yavas pencerede kisa deneme, ogesiz pencerede (oyun, tuval) uzun deneme atlanir.
use crate::*;
use std::collections::HashMap;
use std::sync::mpsc::{channel, RecvTimeoutError};

const FAST: Duration = Duration::from_millis(250);
/// Kisa denemenin ardindan.
const LONG: Duration = Duration::from_millis(1000);
/// Yavas oldugu bilinen pencerede tek deneme.
const FULL: Duration = Duration::from_millis(1250);
/// Is parcacigi acilisi ve teslim icin.
const SLACK: Duration = Duration::from_millis(200);
const TICK: Duration = Duration::from_millis(20);
/// Ogesiz bulunan pencere bu kadar uzun denenmez; ust uste her sonucta uc katina cikar.
const BARE_FIRST: Duration = Duration::from_secs(10);
const BARE_MAX: Duration = Duration::from_secs(300);
const REMEMBER: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Known {
    Slow,
    Bare { since: Instant, ttl: Duration },
}

struct Entry {
    owner: (u32, u64),
    title: String,
    known: Known,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Plan {
    FastThenLong,
    FastOnly,
    LongOnly,
}

#[derive(Default)]
pub(crate) struct Lists(HashMap<isize, Entry>);

impl Lists {
    /// Yavaslik surecin, ogesizlik o anki icerigin (baslik) ozelligidir.
    fn known(&self, w: &WindowInfo) -> Option<Known> {
        let e = self.0.get(&w.hwnd).filter(|e| e.owner == (w.pid, w.start_time))?;
        (e.known == Known::Slow || e.title == w.title).then_some(e.known)
    }

    fn plan(&self, w: &WindowInfo, now: Instant) -> Plan {
        match self.known(w) {
            Some(Known::Slow) => Plan::LongOnly,
            Some(Known::Bare { since, ttl }) if now.saturating_duration_since(since) < ttl => Plan::FastOnly,
            _ => Plan::FastThenLong,
        }
    }

    /// Uzun denemenin sonucu.
    fn learn(&mut self, w: &WindowInfo, found: bool, now: Instant) {
        let known = match (found, self.known(w)) {
            (true, _) => Known::Slow,
            (false, Some(Known::Bare { ttl, .. })) => Known::Bare { since: now, ttl: (ttl * 3).min(BARE_MAX) },
            (false, _) => Known::Bare { since: now, ttl: BARE_FIRST },
        };
        if self.0.len() >= REMEMBER {
            self.0.clear();
        }
        self.0.insert(w.hwnd, Entry { owner: (w.pid, w.start_time), title: w.title.clone(), known });
    }

    fn forget(&mut self, w: &WindowInfo) {
        self.0.remove(&w.hwnd);
    }
}

impl Engine {
    pub(crate) fn list(&self, w: &WindowInfo) -> Result<Vec<Element>> {
        let plan = lock(&self.lists).plan(w, Instant::now());
        if plan != Plan::LongOnly {
            let r = self.parts.elements.list(w, ELEMENT_LIMIT, FAST);
            match &r {
                Ok(v) if v.is_empty() => {}
                Err(Error::Timeout) => {}
                Ok(_) => {
                    lock(&self.lists).forget(w);
                    return r;
                }
                Err(_) => return r,
            }
            if plan == Plan::FastOnly {
                return r;
            }
        }
        let r = self.list_long(w, if plan == Plan::LongOnly { FULL } else { LONG });
        if !matches!(r, Err(Error::Stopped | Error::Paused)) {
            lock(&self.lists).learn(w, r.as_ref().is_ok_and(|v| !v.is_empty()), Instant::now());
        }
        r
    }

    /// Ayri parcacikta: durdurma ve kip degisimi listeyi beklemez.
    fn list_long(&self, w: &WindowInfo, budget: Duration) -> Result<Vec<Element>> {
        let (tx, rx) = channel();
        let (elements, target) = (self.parts.elements.clone(), w.clone());
        std::thread::Builder::new()
            .name("uzun-liste".into())
            .spawn(move || tx.send(elements.list(&target, ELEMENT_LIMIT, budget)))
            .map_err(|e| Error::Os(e.to_string()))?;
        let end = Instant::now() + budget + SLACK;
        loop {
            match rx.recv_timeout(TICK) {
                Ok(r) => return r,
                Err(RecvTimeoutError::Disconnected) => return Err(Error::Os("oge listesi coktu".into())),
                Err(RecvTimeoutError::Timeout) => {}
            }
            self.not_stopped()?;
            if self.mode_changing() {
                return Err(Error::Paused);
            }
            if Instant::now() >= end {
                return Err(Error::Timeout);
            }
        }
    }
}

/// Bos listenin modele soylenen nedeni; doluysa `None`.
pub(crate) fn note(list: &Result<Vec<Element>>) -> Option<String> {
    match list {
        Ok(v) if v.is_empty() => Some("bu pencere hiç öğe bildirmiyor; görüntüye bakıp x,y kullan".into()),
        Ok(_) => None,
        Err(Error::Timeout) => Some(
            "öğe listesi alınamadı: süre doldu. Pencerede öğe yok demek değildir; görüntüye bakıp x,y kullan".into(),
        ),
        Err(e) => Some(format!("öğe listesi alınamadı: {e}")),
    }
}

/// Gunluk icin: "dolu", "bos", "sure", "hata".
pub(crate) fn outcome(list: &Result<Vec<Element>>) -> &'static str {
    match list {
        Ok(v) if v.is_empty() => "bos",
        Ok(_) => "dolu",
        Err(Error::Timeout) => "sure",
        Err(_) => "hata",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(title: &str) -> WindowInfo {
        WindowInfo {
            hwnd: 1,
            pid: 5,
            start_time: 7,
            exe: "a.exe".into(),
            title: title.into(),
            rect: Rect::default(),
            foreground: true,
            elevated: false,
        }
    }

    #[test]
    fn yavas_pencere_baslik_degisse_de_hatirlanir() {
        let (mut l, t, w) = (Lists::default(), Instant::now(), window("a"));
        assert_eq!(l.plan(&w, t), Plan::FastThenLong);
        l.learn(&w, true, t);
        assert_eq!(l.plan(&window("(3) a"), t + BARE_MAX), Plan::LongOnly);
        // Ayni tutamac baska surecin olmus.
        assert_eq!(l.plan(&WindowInfo { pid: 6, ..w.clone() }, t), Plan::FastThenLong);
        // Artik yanit vermiyor: her bakis uzun surmesin.
        l.learn(&w, false, t);
        assert_eq!(l.plan(&w, t), Plan::FastOnly);
    }

    #[test]
    fn ogesiz_pencere_kisa_sure_hatirlanir() {
        let (mut l, t, w) = (Lists::default(), Instant::now(), window("oyun"));
        l.learn(&w, false, t);
        assert_eq!(l.plan(&w, t + BARE_FIRST / 2), Plan::FastOnly);
        assert_eq!(l.plan(&window("menu"), t), Plan::FastThenLong, "baslik degisti");
        let t = t + BARE_FIRST;
        assert_eq!(l.plan(&w, t), Plan::FastThenLong, "suresi doldu");
        // Yine bos: daha seyrek denenir, ama sinirli.
        l.learn(&w, false, t);
        assert_eq!(l.plan(&w, t + BARE_FIRST * 2), Plan::FastOnly);
        for _ in 0..20 {
            l.learn(&w, false, t);
        }
        assert_eq!(l.plan(&w, t + BARE_MAX), Plan::FastThenLong);
    }

    #[test]
    fn notlar_sure_ile_yoklugu_ayirir() {
        let (empty, slow) = (note(&Ok(vec![])).unwrap(), note(&Err(Error::Timeout)).unwrap());
        assert!(empty.contains("öğe bildirmiyor") && !empty.contains("süre"));
        assert!(slow.contains("süre doldu"));
        assert_eq!((outcome(&Ok(vec![])), outcome(&Err(Error::Timeout))), ("bos", "sure"));
    }
}
