//! Ogretilen isi tekrarlama. Her girdi `Engine::act_with` ile gider: risk kapisi, onay ve iki Esc
//! gecerlidir. Hedef dogrulanamazsa tahmin yurutulmez, durulur.
use super::depo::{sade_baslik, tuslari_yaz, Adim, Is, Kayitli, Neden, Oge, Pencere};
use super::kasa::ParolaKasasi;
use super::parola;
use motor::{ActOptions, Cancel, Engine, Observation, ObserveOptions, StepStatus};
use ortak::*;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

/// Motorun bir bakista verdigi en cok oge; dolduysa genis listeye bakilir.
const MOTOR_SINIRI: usize = 150;
const GENIS: usize = 3000;
const YOKLA: Duration = Duration::from_millis(150);

#[derive(Clone, Copy)]
pub struct Sureler {
    pub oge: Duration,
    pub odak: Duration,
    pub pencere: Duration,
    pub acilis: Duration,
}
impl Default for Sureler {
    fn default() -> Self {
        let s = Duration::from_secs;
        Sureler { oge: s(8), odak: s(3), pencere: s(6), acilis: s(20) }
    }
}

pub enum Durak {
    /// Bu adimi kullanici yapacak; sonrakinden surdurulur.
    Elle(String),
    /// Adim icin hicbir sey gonderilmedi: duzeltilince ayni adimdan surdurulebilir.
    Bekle(String),
    /// Pencerenin dogrulugunu kullanici onaylayacak; hicbir sey gonderilmedi.
    Sor(String),
    /// Adim yarim kalmis olabilir; surdurulmez.
    Kes(String),
}
type Sonuc<T> = std::result::Result<T, Durak>;

/// Kayittaki pencere sirasi -> bu oynatmadaki canli pencere.
type Esler = HashMap<usize, isize>;

/// Duraklamalar arasinda korunan pencere bilgisi.
#[derive(Clone, Default)]
pub struct Hal {
    esler: Esler,
    /// Programin tek penceresi ama basligi baska: kullanici onaylamadan yazi ve tus gitmez.
    supheli: Esler,
    /// Onayi istenen pencere; is surdurulurse onaylanmis olur.
    sorulan: Option<(usize, isize, String)>,
    /// Is baslarken acik olan pencereler: isin actigi ayirt edilsin.
    basta: Option<HashSet<isize>>,
}

pub struct Oynatici<'a> {
    pub engine: &'a Engine,
    pub stop: &'a StopToken,
    pub elements: &'a dyn Elements,
    pub desktop: &'a dyn Desktop,
    pub kasa: &'a dyn ParolaKasasi,
    pub durum: &'a dyn Fn(&str),
    pub sure: Sureler,
    pub hal: Hal,
    devir: u64,
}

pub fn hata_metni(e: &Error) -> String {
    match e {
        Error::Stopped => "iki kez Esc'ye basıldı".into(),
        Error::Paused => "fareye ya da klavyeye dokunuldu".into(),
        Error::Denied => "onay verilmedi".into(),
        Error::Timeout => "program zamanında yanıt vermedi".into(),
        Error::Stale(s) => format!("ekran değişti ({s})"),
        Error::Blocked(s) => format!("güvenlik engelledi ({s})"),
        Error::NotFound(s) => format!("bulunamadı ({s})"),
        Error::Unsupported(s) => format!("desteklenmiyor ({s})"),
        Error::Os(s) => format!("Windows hatası ({s})"),
    }
}

/// Role ve ada uyan ogeler. Kayitta bir dugmenin icindeki yazi gorulmus olabilir; listede yalniz
/// dugme vardir: o durumda ayni adli etkilesimli ogeye bakilir.
fn uyanlar<'e>(v: &'e [Element], o: &Oge) -> Vec<&'e Element> {
    let tam: Vec<&Element> = v.iter().filter(|e| Oge::yeni(e) == *o).collect();
    if !tam.is_empty() || !matches!(o.rol.as_str(), "text" | "image" | "group") {
        return tam;
    }
    v.iter()
        .filter(|e| e.name.trim() == o.ad)
        .filter(|e| matches!(e.role.as_str(), "button" | "link" | "tab" | "menuitem" | "checkbox" | "radio" | "row" | "combobox"))
        .collect()
}

impl<'a> Oynatici<'a> {
    pub fn yeni(
        engine: &'a Engine,
        stop: &'a StopToken,
        elements: &'a dyn Elements,
        desktop: &'a dyn Desktop,
        kasa: &'a dyn ParolaKasasi,
        durum: &'a dyn Fn(&str),
        sure: Sureler,
        mut hal: Hal,
    ) -> Self {
        if hal.basta.is_none() {
            hal.basta = engine.windows().ok().map(|v| v.into_iter().map(|w| w.hwnd).collect());
        }
        Oynatici { engine, stop, elements, desktop, kasa, durum, sure, hal, devir: stop.epoch() }
    }

    /// Hata: duran adimin sirasi (0'dan) ve nedeni.
    pub fn oynat(&mut self, is: &Is, bas: usize) -> std::result::Result<(), (usize, Durak)> {
        for (i, k) in is.adimlar.iter().enumerate().skip(bas) {
            (self.durum)(&format!("{} · {}/{}: {}", is.ad, i + 1, is.adimlar.len(), is.anlat(k)));
            let onceki_parola_site = i.checked_sub(1).and_then(|j| match &is.adimlar[j].adim {
                Adim::Parola { site, .. } => Some(site.as_deref()),
                _ => None,
            });
            self.adim(is, k, onceki_parola_site).map_err(|d| (i, d))?;
        }
        Ok(())
    }

    fn denetle(&self) -> Sonuc<()> {
        self.stop.check().map_err(|e| Durak::Kes(hata_metni(&e)))?;
        // Durum duzelse bile araya giren durdurma isi bitirir.
        match self.stop.epoch() == self.devir {
            true => Ok(()),
            false => Err(Durak::Kes("araya girildi".into())),
        }
    }

    fn bekle(&self) -> Sonuc<()> {
        std::thread::sleep(YOKLA);
        self.denetle()
    }

    fn adim(&mut self, is: &Is, k: &Kayitli, onceki_parola_site: Option<Option<&str>>) -> Sonuc<()> {
        self.denetle()?;
        if let Adim::Elle { neden } = &k.adim {
            return Err(Durak::Elle(match neden {
                Neden::Parola => "Burada parola ya da gizli bilgi yazılıyor. Onu kendin yaz (gerekiyorsa Enter'a da bas)".into(),
                Neden::Belirsiz => "Buradaki yazıyı kaydetmedim. Onu kendin yaz".into(),
                Neden::Tuslar(t) => format!("Nereye gittiği kesinleşmeyen tuşlar: {}. Gerekiyorsa kendin bas", tuslari_yaz(t)),
                Neden::Diger(s) => format!("Bunu kaydedemedim ({s}). Kendin yap"),
            }));
        }
        let bozuk = || Durak::Kes("kayıt bozuk: pencere bilgisi yok".into());
        let p = k.p.ok_or_else(bozuk)?;
        let kayit_p = is.pencereler.get(p).ok_or_else(bozuk)?;
        let w = self.pencere(p, kayit_p)?;
        let onceki_parola = onceki_parola_site.is_some();
        let parola_enter_tab = onceki_parola
            && matches!(&k.adim, Adim::Tus { kombo, .. } if matches!(kombo.as_str(), "enter" | "tab"));
        let tarayici_parola = matches!(&k.adim, Adim::Parola { site: Some(_), .. })
            || (parola_enter_tab && matches!(onceki_parola_site, Some(Some(_))));
        // Tarayici parolasinda sayfa basligina guvenilmez; site adresi ayrica dogrulanir.
        let kor = !tarayici_parola
            && (matches!(&k.adim, Adim::Yaz { .. } | Adim::Tus { .. } | Adim::Parola { .. })
                || matches!(&k.adim, Adim::Tikla { oge, .. } if oge.ad.is_empty()));
        if kor && self.hal.supheli.contains_key(&p) {
            return Err(self.sor(p, &w, kayit_p));
        }
        match &k.adim {
            Adim::Pencere | Adim::Elle { .. } => Ok(()),
            Adim::Tikla { oge, dugme, adet, x, y, en, boy } => {
                let ayni_boy = (w.rect.w, w.rect.h) == (*en, *boy);
                self.tikla(&w, oge, *dugme, *adet, (*x, *y), ayni_boy)
            }
            Adim::Yaz { metin, odak } => {
                self.odak(&w, odak, false)?;
                let o = self.bak(&w)?;
                self.yap(Some(o.id), vec![Action::Type { text: metin.clone() }])
            }
            Adim::Parola { alan, site, kimlik } => self.parola_yaz(&is.ad, &w, &kayit_p.exe, alan, site.as_deref(), kimlik),
            Adim::Tus { kombo, adet, odak } => {
                // Kisayol pencereye, Enter/Tab/ok ogeye gider.
                let ogeye = !["ctrl+", "alt+", "win+"].iter().any(|m| kombo.contains(m));
                if ogeye {
                    self.odak(&w, odak, parola_enter_tab)?;
                    if let Some(Some(site)) = onceki_parola_site.filter(|_| parola_enter_tab) {
                        self.site_dogrula(&w, Some(site)).map_err(|x| Durak::Bekle(hata_metni(&x)))?;
                    }
                }
                let mut kalan = *adet as usize;
                while kalan > 0 {
                    let n = kalan.min(motor::MAX_ACTIONS);
                    let o = self.bak(&w).map_err(|d| match d {
                        // Surdurmek basilanlari yineler.
                        Durak::Bekle(s) if kalan < *adet as usize => {
                            Durak::Kes(format!("{adet} tuştan {} tanesi basıldı, sonra {s}", *adet as usize - kalan))
                        }
                        d => d,
                    })?;
                    self.yap(Some(o.id), vec![Action::Key { combo: kombo.clone() }; n])?;
                    kalan -= n;
                }
                Ok(())
            }
            Adim::Kaydir { dx, dy, x, y, en, boy } => {
                let ayni = (w.rect.w, w.rect.h) == (*en, *boy);
                let at = ayni.then(|| (w.rect.x + x, w.rect.y + y));
                let o = self.bak(&w)?;
                self.yap(Some(o.id), vec![Action::Scroll { dx: *dx, dy: *dy, at }])
            }
        }
    }

    fn bak(&self, w: &WindowInfo) -> Sonuc<Observation> {
        self.engine
            .observe(&ObserveOptions { image: false, window: Some(w.hwnd), ..Default::default() })
            .map_err(|e| Durak::Bekle(format!("pencereye bakamadım: {}", hata_metni(&e))))
    }

    fn yap(&self, id: Option<u64>, a: Vec<Action>) -> Sonuc<()> {
        self.denetle()?;
        let r = self.engine.act_with(id, a, &ActOptions { image: false, ..Default::default() });
        for s in &r.steps {
            match &s.status {
                StepStatus::Done => {}
                StepStatus::Failed(e) => return Err(Durak::Kes(hata_metni(e))),
                StepStatus::Planned | StepStatus::Skipped => return Err(Durak::Kes("bu kipte yapılmadı".into())),
            }
        }
        Ok(())
    }

    // --- pencere ---

    fn sor(&mut self, p: usize, w: &WindowInfo, k: &Pencere) -> Durak {
        self.hal.sorulan = Some((p, w.hwnd, sade_baslik(&w.title)));
        let beklenen = if k.baslik.is_empty() { "başlığı kaydedilmemiş bir pencere".into() } else { format!("“{}”", k.baslik) };
        Durak::Sor(format!(
            "beklenen {} penceresi {beklenen}, açık olan “{}”. Yanlış yere yazmamak için hiçbir şey göndermedim. \
             Doğrusu açık olansa “/ogret devam” yaz; değilse önce beklenen pencereyi aç, sonra “/ogret devam” yaz.",
            k.program(),
            w.title
        ))
    }

    /// Kayittaki pencerenin canli karsiligi, onde. Program kapaliysa bir kez acilir.
    fn pencere(&mut self, p: usize, k: &Pencere) -> Sonuc<WindowInfo> {
        let mut son = Instant::now() + self.sure.pencere;
        let mut acildi = false;
        let onay = self.hal.sorulan.take();
        // Is daha once bir pencereye dokunduysa beklenen pencere yeni aciliyor olabilir.
        let ilk = self.hal.esler.is_empty() && self.hal.supheli.is_empty();
        let w = loop {
            self.denetle()?;
            let hepsi = self.engine.windows().map_err(|e| Durak::Bekle(hata_metni(&e)))?;
            if let Some(h) = self.hal.esler.get(&p) {
                match hepsi.iter().find(|w| w.hwnd == *h && w.exe == k.exe) {
                    Some(w) => break w.clone(),
                    None => return Err(Durak::Kes(format!("{} penceresi kapanmış", k.program()))),
                }
            }
            let ayni: Vec<&WindowInfo> =
                hepsi.iter().filter(|w| w.exe == k.exe && !self.hal.esler.values().any(|h| *h == w.hwnd)).collect();
            if let Some(w) = self.sec(&ayni, k) {
                self.hal.supheli.remove(&p);
                self.hal.esler.insert(p, w.hwnd);
                break w.clone();
            }
            // Programin tek penceresi, ama basligi tutmuyor.
            let tek = hepsi.iter().filter(|w| w.exe == k.exe).count() == 1;
            if let Some(w) = ayni.first().filter(|_| tek) {
                if onay.as_ref().is_some_and(|o| *o == (p, w.hwnd, sade_baslik(&w.title))) {
                    self.hal.supheli.remove(&p);
                    self.hal.esler.insert(p, w.hwnd);
                    break (*w).clone();
                }
                if ilk || self.hal.supheli.get(&p) == Some(&w.hwnd) || Instant::now() >= son {
                    self.hal.supheli.insert(p, w.hwnd);
                    break (*w).clone();
                }
            }
            if !acildi && !hepsi.iter().any(|w| w.exe == k.exe) {
                (self.durum)(&format!("{} açılıyor", k.program()));
                self.yap(None, vec![Action::OpenApp { name: acilis_adi(&k.exe).into() }]).map_err(|d| match d {
                    Durak::Kes(s) if self.denetle().is_ok() => Durak::Bekle(format!("{} programını açamadım: {s}. Kendin aç", k.program())),
                    d => d,
                })?;
                acildi = true;
                son = Instant::now() + self.sure.acilis;
            } else if Instant::now() >= son {
                return Err(Durak::Bekle(match ayni.len() {
                    0 | 1 => format!("beklenen {} penceresini (“{}”) bulamadım", k.program(), k.baslik),
                    n => format!("{n} tane {} penceresi açık, hangisi olduğunu bilemedim; yalnız doğru olanı açık bırak", k.program()),
                }));
            }
            self.bekle()?;
        };
        if self.onde(w.hwnd) {
            return Ok(w);
        }
        self.yap(None, vec![Action::FocusWindow { hwnd: w.hwnd }]).map_err(|d| match d {
            Durak::Kes(s) if self.denetle().is_ok() => Durak::Bekle(format!("{} penceresini öne alamadım: {s}", k.program())),
            d => d,
        })?;
        let son = Instant::now() + self.sure.odak;
        loop {
            if self.onde(w.hwnd) {
                // Simge durumundan cikan pencerenin yeri ve boyutu degismistir.
                let hepsi = self.engine.windows().map_err(|e| Durak::Bekle(hata_metni(&e)))?;
                return Ok(hepsi.into_iter().find(|x| x.hwnd == w.hwnd).unwrap_or(w));
            }
            if Instant::now() >= son {
                return Err(Durak::Bekle(format!("{} penceresi öne gelmedi", k.program())));
            }
            self.bekle()?;
        }
    }

    fn onde(&self, h: isize) -> bool {
        self.desktop.foreground().ok().flatten().is_some_and(|w| w.hwnd == h)
    }

    /// Basligi ayni olan; yoksa is sirasinda acilan. Belirsizse None.
    fn sec<'w>(&self, ayni: &[&'w WindowInfo], k: &Pencere) -> Option<&'w WindowInfo> {
        let mut baslikli: Vec<&&WindowInfo> = ayni.iter().filter(|w| w.title == k.baslik).collect();
        if baslikli.is_empty() {
            baslikli = ayni.iter().filter(|w| sade_baslik(&w.title) == sade_baslik(&k.baslik)).collect();
        }
        match baslikli[..] {
            [w] => return Some(w),
            [] => {}
            _ => return baslikli.into_iter().find(|w| self.onde(w.hwnd)).copied(),
        }
        let basta = self.hal.basta.as_ref()?;
        let yeni: Vec<&&WindowInfo> = ayni.iter().filter(|w| !basta.contains(&w.hwnd)).collect();
        match yeni[..] {
            [w] => Some(w),
            _ => None,
        }
    }

    // --- oge ---

    fn tikla(&self, w: &WindowInfo, oge: &Oge, button: Button, count: u8, yer: (i32, i32), ayni_boy: bool) -> Sonuc<()> {
        let nokta = (w.rect.x + yer.0, w.rect.y + yer.1);
        let son = Instant::now() + self.sure.oge;
        if oge.ad.is_empty() {
            if !ayni_boy {
                return Err(Durak::Bekle(
                    "tıklanan yerin adı yok ve pencerenin boyutu kayıttakinden farklı; yanlış yere tıklamamak için durdum".into(),
                ));
            }
            loop {
                let e = self.elements.at_point(nokta.0, nokta.1).ok().flatten();
                if e.is_some_and(|e| e.hwnd == w.hwnd && Oge::yeni(&e) == *oge) {
                    let o = self.bak(w)?;
                    return self.yap(Some(o.id), vec![Action::ClickPoint { x: nokta.0, y: nokta.1, button, count }]);
                }
                if Instant::now() >= son {
                    return Err(Durak::Bekle(format!("tıklanacak yerde beklenen şey ({}) yok", oge.anlat())));
                }
                self.bekle()?;
            }
        }
        let mut neden;
        loop {
            let o = self.bak(w)?;
            // Motorun listesi doluysa ayni adli baska oge disarida kalmis olabilir.
            let genis = (o.elements.len() >= MOTOR_SINIRI)
                .then(|| self.elements.list(w, GENIS, Duration::from_millis(1500)).ok())
                .flatten();
            let liste = genis.as_deref().unwrap_or(&o.elements);
            match uyanlar(liste, oge)[..] {
                [e] if !e.enabled => neden = format!("{} etkin değil", oge.anlat()),
                [e] => {
                    if let Some(m) = o.elements.iter().find(|m| m.runtime_id == e.runtime_id) {
                        return self.yap(Some(o.id), vec![Action::ClickElement { no: m.no, button, count }]);
                    }
                    let (x, y) = e.rect.center();
                    let canli = self.elements.at_point(x, y).ok().flatten();
                    // Dugmenin ortasinda kendi yazisi ya da simgesi gorulebilir.
                    let ici = |c: &Element| {
                        let (cx, cy) = c.rect.center();
                        c.hwnd == e.hwnd && matches!(c.role.as_str(), "text" | "image") && c.name.trim() == oge.ad && e.rect.contains(cx, cy)
                    };
                    if canli.is_some_and(|c| ici(&c) || !uyanlar(std::slice::from_ref(&c), oge).is_empty()) {
                        return self.yap(Some(o.id), vec![Action::ClickPoint { x, y, button, count }]);
                    }
                    neden = format!("{} başka bir şeyin altında", oge.anlat());
                }
                [] => {
                    // Acilir menuler listede yer almaz: noktadaki oge rol ve adiyla aynen o olmali.
                    let e = ayni_boy.then(|| self.elements.at_point(nokta.0, nokta.1).ok().flatten()).flatten();
                    if let Some(e) = e.filter(|e| e.hwnd != w.hwnd && e.enabled && Oge::yeni(e) == *oge) {
                        let (x, y) = e.rect.center();
                        // Motor yalniz pencerenin icine tiklar.
                        if !w.rect.contains(x, y) {
                            return Err(Durak::Elle(format!("{} pencerenin dışına taşıyor. Onu kendin tıkla", oge.anlat())));
                        }
                        return self.yap(Some(o.id), vec![Action::ClickPoint { x, y, button, count }]);
                    }
                    neden = format!("{} bulunamadı", oge.anlat());
                }
                ref v => neden = format!("{} birden çok yerde var ({} tane), hangisi olduğunu bilemedim", oge.anlat(), v.len()),
            }
            if Instant::now() >= son {
                return Err(Durak::Bekle(neden));
            }
            self.bekle()?;
        }
    }

    /// Yazi ve tuslar yalniz kayittaki alan odaktayken gider.
    fn odak(&self, w: &WindowInfo, oge: &Oge, parola_izin: bool) -> Sonuc<()> {
        let son = Instant::now() + self.sure.odak;
        loop {
            let e = self.elements.focused().ok().flatten().filter(|e| e.hwnd == w.hwnd);
            if !parola_izin && e.as_ref().is_some_and(|e| e.password) {
                return Err(Durak::Bekle("odakta parola alanı var; oraya yazmam".into()));
            }
            if e.as_ref().is_some_and(|e| Oge::yeni(e) == *oge) {
                return Ok(());
            }
            if Instant::now() >= son {
                let simdi = e.map_or("bilinmiyor".into(), |e| Oge::yeni(&e).anlat());
                return Err(Durak::Bekle(format!("yazılacak yer odakta değil (beklenen: {}, şu an: {simdi})", oge.anlat())));
            }
            self.bekle()?;
        }
    }

    fn site_dogrula(&self, w: &WindowInfo, beklenen_site: Option<&str>) -> std::result::Result<(), Error> {
        if !parola::tarayici_mi(&w.exe) {
            return Ok(());
        }
        let Some(beklenen) = beklenen_site else {
            return Err(Error::Blocked("tarayıcı parola alanı için kayıtlı https site adresi yok".into()));
        };
        let url = self
            .elements
            .focused_document_url()
            .ok()
            .flatten()
            .filter(|(h, _)| *h == w.hwnd)
            .map(|(_, u)| u);
        let Some(url) = url else {
            return Err(Error::Blocked("tarayıcı sayfa adresi okunamadı; parola yazılmadı".into()));
        };
        if parola::https_site(&url).as_deref() != Some(beklenen) {
            return Err(Error::Blocked(format!("site adresi uyuşmuyor (beklenen: {beklenen})")));
        }
        Ok(())
    }

    /// Baslik parola sorulurken ya da yazilirken degismis olabilir: her seferinde yeniden bakilir.
    fn yasak(&self, w: &WindowInfo, e: &Element, site: Option<&str>) -> std::result::Result<bool, Error> {
        Ok(parola::yasak_parola_yeri(&self.desktop.refresh(w)?, e, site))
    }

    fn parola_yerini_dogrula(
        &self,
        w: &WindowInfo,
        kayit_exe: &str,
        alan: &Oge,
        beklenen_site: Option<&str>,
    ) -> Sonuc<Element> {
        if w.exe != kayit_exe {
            return Err(Durak::Bekle("beklenen program açık değil; parola yazmadım".into()));
        }
        let son = Instant::now() + self.sure.odak;
        let e = loop {
            self.denetle()?;
            if !self.onde(w.hwnd) {
                if Instant::now() >= son {
                    return Err(Durak::Bekle("beklenen pencere önde değil; parola yazmadım".into()));
                }
                self.bekle()?;
                continue;
            }
            let e = self.elements.focused().ok().flatten().filter(|e| e.hwnd == w.hwnd);
            if let Some(e) = e {
                if !e.password {
                    return Err(Durak::Bekle("odaktaki alan parola alanı değil; yazmadım".into()));
                }
                if Oge::yeni(&e) == *alan {
                    break e;
                }
            }
            if Instant::now() >= son {
                return Err(Durak::Bekle(format!("beklenen parola alanı ({}) odakta değil", alan.anlat())));
            }
            self.bekle()?;
        };
        self.site_dogrula(w, beklenen_site).map_err(|x| Durak::Bekle(hata_metni(&x)))?;
        if self.yasak(w, &e, beklenen_site).map_err(|x| Durak::Bekle(hata_metni(&x)))? {
            return Err(Durak::Elle(
                "Banka, kart, CVV veya tek kullanımlık kod alanına parola yazmam. Onu kendin yaz".into(),
            ));
        }
        Ok(e)
    }

    fn parola_yaz(
        &self,
        is_ad: &str,
        w: &WindowInfo,
        kayit_exe: &str,
        alan: &Oge,
        site: Option<&str>,
        kimlik: &str,
    ) -> Sonuc<()> {
        let mut hedef = self.parola_yerini_dogrula(w, kayit_exe, alan, site)?;
        let gizli = match self.kasa.oku(kimlik) {
            Ok(Some(g)) => g,
            Ok(None) => {
                let yer = match site {
                    Some(s) => format!("{s} sitesi"),
                    None => format!("{} programı", kayit_exe.strip_suffix(".exe").unwrap_or(kayit_exe)),
                };
                let aciklama = format!(
                    "“{is_ad}” işi için {yer} parolasını gir.\nWindows Kimlik Bilgileri Yöneticisi'nde saklanır; günlüğe ve modele girmez."
                );
                let Some(g) = self
                    .kasa
                    .sor_ve_yaz(kimlik, "Ajan · Parola", &aciklama)
                    .map_err(Durak::Bekle)?
                else {
                    return Err(Durak::Bekle("Parola girilmedi. Hazır olunca “/ogret devam” yaz".into()));
                };
                // Kimlik penceresi kapandiktan sonra hedef pencereyi tekrar one getir ve yeniden dogrula.
                if !self.onde(w.hwnd) {
                    let _ = self.yap(None, vec![Action::FocusWindow { hwnd: w.hwnd }]);
                }
                hedef = self.parola_yerini_dogrula(w, kayit_exe, alan, site)?;
                g
            }
            Err(e) => return Err(Durak::Bekle(e)),
        };
        let r = gizli.ile_str(|s| {
            self.engine.type_verified_password(w, &hedef, s, &Cancel::default(), &|| {
                self.site_dogrula(w, site)?;
                if self.yasak(w, &hedef, site)? {
                    return Err(Error::Blocked("yasak parola alani".into()));
                }
                Ok(())
            })
        });
        r.map_err(|e| Durak::Kes(hata_metni(&e)))
    }
}

/// Exe adi Baslat'taki addan farkli olan yaygin programlar; gerisi exe adiyla acilir.
fn acilis_adi(exe: &str) -> &str {
    match exe {
        "calculatorapp.exe" | "calculator.exe" | "win32calc.exe" => "hesap makinesi",
        "systemsettings.exe" => "ayarlar",
        "windowsterminal.exe" => "terminal",
        "photos.exe" | "microsoft.photos.exe" => "fotograflar",
        "snippingtool.exe" => "ekran alintisi araci",
        "winstore.app.exe" => "microsoft store",
        "powerpnt.exe" => "powerpoint",
        _ => exe,
    }
}
