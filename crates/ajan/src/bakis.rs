//! Ekran okunurken arayuze haber verir (cam kenar). Okumanin sonucuna dokunmaz.
use ortak::{Element, ElementAct, Elements, Frame, Rect, Result, Screen, StopToken, Target, WindowInfo};
use std::sync::Arc;
use std::time::Duration;

/// Okunacak yer; ikinci deger: goruntu alinacak (yalniz oge listesi degil).
pub type Haber = Arc<dyn Fn(Rect, bool) + Send + Sync>;

pub struct Ekran<S>(pub S, pub Haber);
impl<S: Screen> Ekran<S> {
    fn haber(&self, t: &Target) {
        let yer = match t {
            Target::Window(w) => Some(w.rect),
            Target::Monitor(i) => self.0.monitors().ok().and_then(|m| m.get(*i as usize).copied()),
        };
        if let Some(y) = yer {
            (self.1)(y, true);
        }
    }
}
impl<S: Screen> Screen for Ekran<S> {
    fn capture(&self, target: &Target, max_edge: u32) -> Result<Frame> {
        self.haber(target);
        self.0.capture(target, max_edge)
    }
    fn capture_hash(&self, target: &Target) -> Result<Option<(Rect, u64)>> {
        self.haber(target);
        self.0.capture_hash(target)
    }
    fn monitors(&self) -> Result<Vec<Rect>> {
        self.0.monitors()
    }
}

pub struct Ogeler<E>(pub E, pub Haber);
impl<E: Elements> Elements for Ogeler<E> {
    fn list(&self, window: &WindowInfo, limit: usize, budget: Duration) -> Result<Vec<Element>> {
        (self.1)(window.rect, false);
        self.0.list(window, limit, budget)
    }
    fn refind(&self, element: &Element) -> Result<Element> {
        self.0.refind(element)
    }
    fn full_value(&self, element: &Element) -> Result<Option<String>> {
        self.0.full_value(element)
    }
    fn at_point(&self, x: i32, y: i32) -> Result<Option<Element>> {
        self.0.at_point(x, y)
    }
    fn focused(&self) -> Result<Option<Element>> {
        self.0.focused()
    }
    fn focused_document_url(&self) -> Result<Option<(isize, String)>> {
        self.0.focused_document_url()
    }
    fn act(&self, stop: &StopToken, element: &Element, act: ElementAct, text: Option<&str>) -> Result<()> {
        self.0.act(stop, element, act, text)
    }
}

#[cfg(test)]
mod testler {
    use super::*;
    use ortak::Error;
    use std::sync::Mutex;

    const A: Rect = Rect { x: 0, y: 0, w: 1920, h: 1080 };
    const B: Rect = Rect { x: 1920, y: 0, w: 1280, h: 1024 };

    /// Cagrilari haberle ayni gunluge yazar: sira da sinanir.
    struct Sahte(Arc<Mutex<Vec<String>>>);
    impl Sahte {
        fn yaz(&self, s: &str) {
            self.0.lock().unwrap().push(s.into());
        }
    }
    impl Screen for Sahte {
        fn capture(&self, _: &Target, en: u32) -> Result<Frame> {
            self.yaz("goruntu");
            Ok(Frame { jpeg: vec![1], width: en, height: 1, region: A, hash: 7 })
        }
        fn capture_hash(&self, _: &Target) -> Result<Option<(Rect, u64)>> {
            self.yaz("ozet");
            Ok(Some((B, 9)))
        }
        fn monitors(&self) -> Result<Vec<Rect>> {
            Ok(vec![A, B])
        }
    }
    impl Elements for Sahte {
        fn list(&self, _: &WindowInfo, _: usize, _: Duration) -> Result<Vec<Element>> {
            self.yaz("liste");
            Err(Error::Timeout)
        }
        fn refind(&self, _: &Element) -> Result<Element> {
            Err(Error::Timeout)
        }
        fn full_value(&self, _: &Element) -> Result<Option<String>> {
            Ok(Some("tam".into()))
        }
        fn at_point(&self, _: i32, _: i32) -> Result<Option<Element>> {
            Ok(None)
        }
        fn focused(&self) -> Result<Option<Element>> {
            Ok(None)
        }
        fn focused_document_url(&self) -> Result<Option<(isize, String)>> {
            Ok(Some((3, "https://a".into())))
        }
        fn act(&self, _: &StopToken, _: &Element, _: ElementAct, _: Option<&str>) -> Result<()> {
            self.yaz("eylem");
            Ok(())
        }
    }
    fn kur() -> (Arc<Mutex<Vec<String>>>, Haber) {
        let g: Arc<Mutex<Vec<String>>> = Arc::default();
        let h = g.clone();
        (g, Arc::new(move |r, goruntu| h.lock().unwrap().push(format!("bak {} {goruntu}", r.x))))
    }
    fn pencere() -> WindowInfo {
        WindowInfo { hwnd: 1, pid: 1, start_time: 0, exe: "a.exe".into(), title: "a".into(), rect: Rect { x: 40, ..B }, foreground: true, elevated: false }
    }
    fn oge() -> Element {
        Element {
            no: 1, role: "button".into(), name: "a".into(), value: None, rect: A, enabled: true, focused: false, password: false, hwnd: 1, runtime_id: vec![], acts: vec![],
        }
    }

    #[test]
    fn goruntuden_once_haber_verir_sonucu_degistirmez() {
        let (g, h) = kur();
        let e = Ekran(Sahte(g.clone()), h);
        let f = e.capture(&Target::Monitor(1), 640).unwrap();
        assert_eq!((f.width, f.hash, f.region), (640, 7, A));
        assert_eq!(e.capture_hash(&Target::Window(pencere())).unwrap(), Some((B, 9)));
        assert_eq!(*g.lock().unwrap(), ["bak 1920 true", "goruntu", "bak 40 true", "ozet"]);
        // Olmayan ekranda haber yok, hata asil okuyucuya kalir.
        g.lock().unwrap().clear();
        let _ = e.capture(&Target::Monitor(5), 64);
        assert_eq!(*g.lock().unwrap(), ["goruntu"]);
        assert_eq!(e.monitors().unwrap(), [A, B]);
    }
    #[test]
    fn yalniz_liste_haber_verir() {
        let (g, h) = kur();
        let o = Ogeler(Sahte(g.clone()), h);
        assert!(matches!(o.list(&pencere(), 5, Duration::ZERO), Err(Error::Timeout)), "hata aynen doner");
        assert_eq!(*g.lock().unwrap(), ["bak 40 false", "liste"]);
        g.lock().unwrap().clear();
        o.act(&StopToken::new(), &oge(), ElementAct::Invoke, None).unwrap();
        assert!(o.focused().unwrap().is_none() && o.at_point(1, 1).unwrap().is_none() && o.refind(&oge()).is_err());
        // Varsayilani olan yontemler de asil okuyucuya gider.
        assert_eq!(o.full_value(&oge()).unwrap().as_deref(), Some("tam"));
        assert_eq!(o.focused_document_url().unwrap().unwrap().0, 3);
        assert_eq!(*g.lock().unwrap(), ["eylem"]);
    }
}
