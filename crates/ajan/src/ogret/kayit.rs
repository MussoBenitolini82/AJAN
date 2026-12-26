//! Ham girdi olaylarindan adim cikarma.
//!
//! Parola kurali: bir tus ancak kendisinden ONCE ve SONRA yapilan iki odak sorgusu ayni, parola
//! olmayan ogeyi gosterdiyse ve arada odagi tasiyabilecek (tik, Tab, Enter, kisayol) hicbir sey
//! olmadiysa saklanir. O ana dek yalniz bellekte bekler; kesinlesmezse atilir ve adim
//! "kullanici kendi yazacak" olur.
use super::depo::{Adim, Kayitli, Neden, Oge, Pencere};
use super::parola;
use crate::panolar::sifre_benzeri_mi;
use giris::{Cevirici, Cozum, HamOlay, HamTur, HamTus, KayitDurumu};
use ortak::*;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const EN_COK_ADIM: usize = 200;
pub const EN_COK_SURE: Duration = Duration::from_secs(600);
/// Bitiste bekleyen yazi, kaydirma ve pencere adimi eklenebilir.
const SON_PAY: usize = 4;
const EN_UZUN_METIN: usize = 4000;
/// Tus/tik sonrasi uygulamanin odagi tasimasi icin en az sure.
const DURULMA: Duration = Duration::from_millis(30);
/// Tab/tik sonrasi odak hala eski ogedeyse uygulama gecikiyor olabilir.
const GECIKME: Duration = Duration::from_millis(250);
/// Tiktan bu kadar sonra gelen "orada ne var" cevabi tikin sonucunu gosterebilir.
const BAYAT: Duration = Duration::from_millis(200);
/// Kancanin suresi alicininkinden en cok bu kadar once dolar.
const PAY: Duration = Duration::from_secs(5);
const CIFT_TIK: Duration = Duration::from_millis(500);
const SIK: Duration = Duration::from_millis(40);
const SEYREK: Duration = Duration::from_millis(250);

#[derive(Clone)]
pub struct Cevre {
    pub elements: Arc<dyn Elements>,
    pub desktop: Arc<dyn Desktop>,
    pub sinif: Arc<dyn Fn(isize) -> String + Send + Sync>,
    /// Ajan'in kendi kisayollari ("ctrl+alt+space"); isin parcasi degildir.
    pub kisayollar: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bitis {
    Kullanici,
    Sure,
    Adim,
    /// Olay kacti: kayit eksik.
    Kayip,
}

pub struct Kayit {
    pub pencereler: Vec<Pencere>,
    pub adimlar: Vec<Kayitli>,
    /// Baslat, gorev cubugu ve masaustundeki kaydedilmeyen hareketler.
    pub atlanan: usize,
    pub son: Bitis,
}

type Kimlik = (isize, Vec<i32>);

#[derive(Clone, PartialEq, Eq)]
enum Gizlilik {
    Acik,
    Parola { site: Option<String> },
    Elle,
}

/// Ard arda ayni cikan odak sorgulari.
struct Odak {
    no: u64,
    kimlik: Kimlik,
    oge: Oge,
    gizlilik: Gizlilik,
    /// Zincirin ilk sorgusunun bittigi an.
    ilk: Instant,
}

struct Bekleyen {
    an: Instant,
    no: u64,
    on: isize,
    cozum: Cozum,
}

struct Metin {
    pencere: isize,
    kimlik: Kimlik,
    oge: Oge,
    s: String,
}

struct Basis {
    an: Instant,
    dugme: Button,
    x: i32,
    y: i32,
    pencere: isize,
    /// Bu basisin adimi; kaydedilmediyse None.
    adim: Option<usize>,
    rect: Rect,
}

struct Teker {
    pencere: isize,
    yatay: i32,
    dikey: i32,
    x: i32,
    y: i32,
}

pub struct Isleyici {
    c: Cevre,
    cevirici: Cevirici,
    pencereler: Vec<(isize, Pencere)>,
    /// Son gorulen pencere bilgileri: tikla kapanan pencere sonradan sorulamaz.
    gorulen: HashMap<isize, WindowInfo>,
    adimlar: Vec<Kayitli>,
    atlanan: usize,
    odak: Option<Odak>,
    onceki_kimlik: Option<Kimlik>,
    tasima: Option<Instant>,
    tasima_yerinde: Option<Instant>,
    islenen_no: u64,
    bekleyen: Vec<Bekleyen>,
    metin: Option<Metin>,
    /// Kullaniciya birakilan alan: oradaki sonraki harfler de saklanmaz.
    elle_kimlik: Option<Kimlik>,
    /// Son bakilan yazi alani ve orada yazilanin gizli sayilip sayilmadigi: adres her sorguda okunmasin.
    yazi_yeri: Option<(Kimlik, bool)>,
    basis: Option<Basis>,
    teker: Option<Teker>,
    ilk_on: Option<isize>,
    son_on: Option<isize>,
}

/// Bosluk basinca yazi degil "bas" anlamina gelen ogeler.
fn basilir(rol: &str) -> bool {
    matches!(rol, "button" | "checkbox" | "radio" | "tab" | "menuitem" | "link" | "row" | "slider")
}

fn sirali(kombo: &str) -> Vec<String> {
    let mut v: Vec<String> = kombo.to_lowercase().split('+').map(|p| p.trim().to_string()).collect();
    for p in &mut v {
        if matches!(p.as_str(), "boşluk" | "bosluk") {
            *p = "space".into();
        } else if p == "control" {
            *p = "ctrl".into();
        }
    }
    v.sort();
    v
}

impl Isleyici {
    pub fn yeni(c: Cevre) -> Self {
        Isleyici {
            c,
            cevirici: Cevirici::default(),
            pencereler: vec![],
            gorulen: HashMap::new(),
            adimlar: vec![],
            atlanan: 0,
            odak: None,
            onceki_kimlik: None,
            tasima: None,
            tasima_yerinde: None,
            islenen_no: 0,
            bekleyen: vec![],
            metin: None,
            elle_kimlik: None,
            yazi_yeri: None,
            basis: None,
            teker: None,
            ilk_on: None,
            son_on: None,
        }
    }

    pub fn dolu(&self) -> bool {
        self.adimlar.len() + SON_PAY >= EN_COK_ADIM
    }

    /// Baslat, arama, gorev cubugu ve masaustu: oynatma programi zaten kendisi acar.
    fn kabuk(&self, h: isize) -> bool {
        matches!(
            (self.c.sinif)(h).as_str(),
            "Shell_TrayWnd"
                | "Shell_SecondaryTrayWnd"
                | "NotifyIconOverflowWindow"
                | "TopLevelWindowForOverflowXamlIsland"
                | "XamlExplorerHostIslandWindow"
                | "TaskListThumbnailWnd"
                | "Windows.UI.Core.CoreWindow"
                | "Progman"
                | "WorkerW"
        )
    }

    pub fn isle(&mut self, o: HamOlay) {
        match o.tur {
            HamTur::Tus(t) => self.tus(&o, &t),
            HamTur::Bas { dugme, x, y, basili } => {
                let degistirici = basili.shift || basili.ctrl || basili.alt || basili.win;
                self.tasindi(&o, true);
                self.bas(&o, dugme, x, y, degistirici);
            }
            HamTur::Birak { dugme, x, y } => {
                self.tasindi(&o, false);
                self.birak(dugme, x, y);
            }
            HamTur::Teker { yatay, dikey, x, y } => self.teker(o.pencere, yatay, dikey, x, y),
        }
    }

    /// Odagi tasiyabilecek olay: eski odak bilgisi artik kanit degildir.
    fn tasindi(&mut self, o: &HamOlay, yerinde: bool) {
        self.bekleyeni_at();
        self.metni_bitir();
        self.cevirici.birak();
        self.elle_kimlik = None;
        self.tasima = Some(o.an);
        if yerinde {
            self.tasima_yerinde = Some(o.an);
            self.onceki_kimlik = self.odak.as_ref().map(|k| k.kimlik.clone());
        }
        self.odak = None;
        self.islenen_no = o.odak_no + 1;
    }

    // --- klavye ---

    fn tus(&mut self, o: &HamOlay, t: &HamTus) {
        let cozum = self.cevirici.cevir(t);
        let tasir = o.odak_tasir();
        let kabuk = self.kabuk(o.pencere);
        if kabuk || self.bizim(&cozum) || cozum == Cozum::Yok {
            self.atlanan += usize::from(kabuk);
            if tasir {
                self.tasindi(o, false);
            }
            return;
        }
        // Dugmedeki bosluk basmaktir: sonrasinda odak baska yere gecebilir.
        let bosluk = cozum == Cozum::Yazi(" ".into()) && self.odak.as_ref().is_some_and(|k| basilir(&k.oge.rol));
        if !tasir && !bosluk {
            self.bekleyen.push(Bekleyen { an: o.an, no: o.odak_no, on: o.pencere, cozum });
            return;
        }
        // Sonradan dogrulanamaz: onceki kanit yetmeli ve arada kesinlesmemis tus kalmamali.
        let odak_eslesir = self
            .odak
            .as_ref()
            .is_some_and(|k| k.no == o.odak_no && k.kimlik.0 == o.pencere && o.an >= k.ilk);
        if let Some(Gizlilik::Parola { site }) = self.odak.as_ref().filter(|_| odak_eslesir).map(|k| k.gizlilik.clone()) {
            let oge = self.odak.as_ref().map(|k| k.oge.clone()).unwrap_or_default();
            if !self.bekleyen.is_empty() {
                self.bekleyen.clear();
                self.metin = None;
                self.parola_ekle(o.pencere, oge.clone(), site.clone());
            }
            let gecis = match &cozum {
                Cozum::Kisayol(k) if matches!(k.as_str(), "shift+tab" | "esc" | "alt+f4") => Some(k.clone()),
                _ => None,
            };
            if matches!(&cozum, Cozum::Kisayol(k) if k == "enter" || k == "tab") {
                let sekme = matches!(&cozum, Cozum::Kisayol(k) if k == "tab");
                self.tus_ekle(o.pencere, cozum, oge);
                self.tasindi(o, sekme);
            } else if let Some(k) = gecis {
                // Alana bir sey yazmaz: parola adimi degildir.
                self.tasindi(o, k == "shift+tab");
                self.elle(Neden::Tuslar(vec![k]), o.pencere);
            } else {
                self.parola_ekle(o.pencere, oge, site);
                self.tasindi(o, false);
            }
            return;
        }
        let kesin = self.bekleyen.is_empty()
            && odak_eslesir
            && self.odak.as_ref().is_some_and(|k| k.gizlilik == Gizlilik::Acik);
        let gizlilik = self.odak.as_ref().map(|k| k.gizlilik.clone()).unwrap_or(Gizlilik::Acik);
        let oge = self.odak.as_ref().map(|k| k.oge.clone()).unwrap_or_default();
        self.bekleyeni_at();
        self.metni_bitir();
        if kesin {
            let cozum = if bosluk { Cozum::Kisayol("space".into()) } else { cozum };
            let sekme = matches!(&cozum, Cozum::Kisayol(k) if k.ends_with("tab"));
            self.tus_ekle(o.pencere, cozum, oge);
            if bosluk {
                (self.odak, self.tasima) = (None, Some(o.an));
            } else {
                self.tasindi(o, sekme);
            }
        } else {
            self.kesinlesmedi(&cozum, &gizlilik, &oge, o.pencere);
            self.tasindi(o, false);
            if !tasir {
                // Kanca bosluk icin sayaci artirmaz; ileri sayilirsa sonraki sorgular hep atilir.
                self.islenen_no = o.odak_no;
            }
        }
    }

    /// Ajan'in kendi kisayolu ya da yalniz pencere degistiren tuslar; pencere zaten adimda yazar.
    fn bizim(&self, c: &Cozum) -> bool {
        let Cozum::Kisayol(k) = c else { return false };
        matches!(k.as_str(), "alt+tab" | "alt+shift+tab" | "ctrl+alt+tab" | "win+tab" | "alt+esc" | "alt+shift+esc")
            || self.c.kisayollar.iter().any(|b| sirali(b) == sirali(k))
    }

    fn bekleyeni_at(&mut self) {
        let gizlilik = self.odak.as_ref().map(|k| k.gizlilik.clone()).unwrap_or(Gizlilik::Acik);
        let oge = self.odak.as_ref().map(|k| k.oge.clone()).unwrap_or_default();
        for b in std::mem::take(&mut self.bekleyen) {
            self.kesinlesmedi(&b.cozum, &gizlilik, &oge, b.on);
        }
    }

    /// Yaziyi atar; kisayol ve yon tusu gizli olmadigindan adiyla soylenir (parola alani disinda).
    fn kesinlesmedi(&mut self, c: &Cozum, gizlilik: &Gizlilik, oge: &Oge, h: isize) {
        match gizlilik {
            Gizlilik::Parola { site } => {
                self.metin = None;
                self.parola_ekle(h, oge.clone(), site.clone());
            }
            Gizlilik::Elle => {
                self.metin = None;
                self.elle(Neden::Parola, h);
            }
            Gizlilik::Acik => {
                let neden = match c {
                    Cozum::Kisayol(k) => Neden::Tuslar(vec![k.clone()]),
                    _ => Neden::Belirsiz,
                };
                if !matches!(neden, Neden::Tuslar(_)) {
                    // Alanin yarisi kaydedilip yarisi kullaniciya birakilmaz.
                    self.metin = None;
                }
                self.elle(neden, h);
            }
        }
    }

    fn parola_ekle(&mut self, h: isize, alan: Oge, site: Option<String>) {
        self.metni_bitir();
        self.tekeri_bitir();
        let p = self.pencere_no(h);
        let ayni = |k: &Kayitli| {
            k.p == p
                && matches!(&k.adim, Adim::Parola { alan: a, site: s, .. } if a == &alan && s == &site)
        };
        if !self.adimlar.last().is_some_and(ayni) {
            self.ekle(h, Adim::Parola { alan, site, kimlik: parola::yeni_kimlik() });
        }
    }

    /// Odagi sorar; bekleyen tuslari kesinlestirir ya da atar. `no`: kancanin sayaci.
    pub fn odak_bak(&mut self, no: &dyn Fn() -> u64) {
        let bas = Instant::now();
        let once = no();
        let r = self.oku();
        // Sorgu sirasinda tik/Tab geldiyse ya da kuyrukta bekliyorsa bu cevap hicbir seye kanit degil.
        if no() != once || once != self.islenen_no {
            return;
        }
        let Some((kimlik, oge, gizlilik)) = r else {
            self.odak = None;
            self.bekleyeni_at();
            return;
        };
        let erken = self.tasima.is_some_and(|t| bas < t + DURULMA)
            || (self.onceki_kimlik.as_ref() == Some(&kimlik) && self.tasima_yerinde.is_some_and(|t| bas < t + GECIKME));
        if erken {
            return;
        }
        let zincir = self.odak.take().filter(|k| k.no == once && k.kimlik == kimlik && k.gizlilik == gizlilik);
        let ilk = zincir.as_ref().map(|k| k.ilk);
        for b in std::mem::take(&mut self.bekleyen) {
            if b.on != kimlik.0 {
                // Tus baska pencereye gitmisti: bu alanin ne oldugu onun icin bir sey soylemez.
                self.kesinlesmedi(&b.cozum, &Gizlilik::Acik, &Oge::default(), b.on);
                continue;
            }
            let kesin = gizlilik == Gizlilik::Acik
                && b.no == once
                && ilk.is_some_and(|i| b.an >= i)
                && b.an <= bas;
            if self.elle_kimlik.as_ref() == Some(&kimlik) {
                continue;
            }
            if kesin {
                self.yazildi(b, &kimlik, &oge);
            } else {
                self.kesinlesmedi(&b.cozum, &gizlilik, &oge, b.on);
                if gizlilik != Gizlilik::Acik || !matches!(b.cozum, Cozum::Kisayol(_)) {
                    self.elle_kimlik = Some(kimlik.clone());
                }
            }
        }
        self.odak = Some(Odak { no: once, kimlik, oge, gizlilik, ilk: ilk.unwrap_or_else(Instant::now) });
    }

    /// Odaktaki oge ve oraya yazilanin saklanip saklanamayacagi. Belirsizlik `Elle` ya da `None`'dir.
    fn oku(&mut self) -> Option<(Kimlik, Oge, Gizlilik)> {
        let w = self.c.desktop.foreground().ok()??;
        if w.pid == std::process::id() {
            return None;
        }
        self.gorulen.insert(w.hwnd, w.clone());
        if !self.kabuk(w.hwnd) {
            self.ilk_on.get_or_insert(w.hwnd);
            self.son_on = Some(w.hwnd);
        }
        let e = self.c.elements.focused().ok()??;
        if e.hwnd != w.hwnd || e.runtime_id.is_empty() {
            return None;
        }
        let tarayici = parola::tarayici_mi(&w.exe);
        let site = || {
            let url = self.c.elements.focused_document_url().ok().flatten().filter(|(h, _)| tarayici && *h == w.hwnd);
            url.and_then(|(_, u)| parola::https_site(&u))
        };
        let gizlilik = if e.password {
            let site = if tarayici { site() } else { None };
            if (tarayici && site.is_none()) || parola::yasak_parola_yeri(&w, &e, site.as_deref()) {
                Gizlilik::Elle
            } else {
                Gizlilik::Parola { site }
            }
        } else {
            // Guvenlik kapisinin yazmadan once soracagi yer (banka, terminal, guvenlik kodu) de gizlidir.
            let ctx = RiskContext { mode: Mode::Drive, window: Some(&w), element: None, focused: Some(&e) };
            let kimlik = (w.hwnd, e.runtime_id.clone());
            let gizli_yer = match &self.yazi_yeri {
                Some((k, g)) if *k == kimlik => *g,
                _ => {
                    let g = parola::gizli_yazi_yeri(&e, if tarayici { site() } else { None }.as_deref());
                    self.yazi_yeri = Some((kimlik, g));
                    g
                }
            };
            if gizli_yer || guvenlik::assess(&Action::Type { text: "a".into() }, &ctx) != Risk::Allow {
                Gizlilik::Elle
            } else {
                Gizlilik::Acik
            }
        };
        Some(((w.hwnd, e.runtime_id.clone()), Oge::yeni(&e), gizlilik))
    }

    fn yazildi(&mut self, b: Bekleyen, kimlik: &Kimlik, oge: &Oge) {
        if self.metin.as_ref().is_some_and(|m| m.kimlik != *kimlik || m.s.chars().count() >= EN_UZUN_METIN) {
            self.metni_bitir();
        }
        match b.cozum {
            Cozum::Yazi(s) => {
                self.tekeri_bitir();
                self.metin
                    .get_or_insert_with(|| Metin { pencere: b.on, kimlik: kimlik.clone(), oge: oge.clone(), s: String::new() })
                    .s
                    .push_str(&s);
            }
            Cozum::Geri => {
                if self.metin.as_mut().and_then(|m| m.s.pop()).is_none() {
                    self.metin = None;
                    self.tus_ekle(b.on, Cozum::Kisayol("backspace".into()), oge.clone());
                }
            }
            c => self.tus_ekle(b.on, c, oge.clone()),
        }
    }

    fn tus_ekle(&mut self, h: isize, c: Cozum, odak: Oge) {
        self.metni_bitir();
        let kombo = match c {
            Cozum::Kisayol(k) => k,
            _ => return self.elle(Neden::Diger("tanınmayan tuş".into()), h),
        };
        if self.teker.is_none() {
            let p = self.pencere_no(h);
            if let Some(Kayitli { p: q, adim: Adim::Tus { kombo: k, adet, odak: o } }) = self.adimlar.last_mut() {
                if p.is_some() && *q == p && *k == kombo && *o == odak && *adet < 200 {
                    *adet += 1;
                    return;
                }
            }
        }
        self.ekle(h, Adim::Tus { kombo, adet: 1, odak });
    }

    fn metni_bitir(&mut self) {
        let Some(m) = self.metin.take().filter(|m| !m.s.is_empty()) else { return };
        let gizli = sifre_benzeri_mi(&m.s) || {
            let w = self.gorulen.get(&m.pencere);
            let ctx = RiskContext { mode: Mode::Drive, window: w, element: None, focused: None };
            matches!(guvenlik::assess(&Action::Type { text: m.s.clone() }, &ctx), Risk::Block(_))
        };
        match gizli {
            true => self.elle(Neden::Parola, m.pencere),
            false => self.ekle(m.pencere, Adim::Yaz { metin: m.s, odak: m.oge }),
        }
    }

    // --- fare ---

    fn bas(&mut self, o: &HamOlay, dugme: Button, x: i32, y: i32, degistirici: bool) {
        let onceki = self.basis.take();
        if self.kabuk(o.pencere) {
            self.atlanan += 1;
            return;
        }
        if let Some(mut b) = onceki.filter(|b| {
            b.dugme == dugme
                && b.pencere == o.pencere
                && o.an.saturating_duration_since(b.an) <= CIFT_TIK
                && (b.x - x).abs() <= 4
                && (b.y - y).abs() <= 4
        }) {
            if let Some(i) = b.adim.filter(|i| i + 1 == self.adimlar.len()) {
                if let Adim::Tikla { adet, .. } = &mut self.adimlar[i].adim {
                    if *adet < 3 && !degistirici {
                        *adet += 1;
                        b.an = o.an;
                        self.basis = Some(b);
                        return;
                    }
                }
            }
        }
        // Once oge: dugme birakilinca menu ya da pencere kapanabilir.
        let e = self.c.elements.at_point(x, y).ok().flatten().filter(|e| e.hwnd == o.pencere);
        // Kuyrukta beklemis tikta ekran coktan degismis olabilir.
        let bayat = o.an.elapsed() > BAYAT;
        // Menu gibi acilir pencere listede yoktur; ait oldugu pencere ondekidir.
        let w = self.pencere(o.pencere).or_else(|| self.pencere(o.on));
        let rect = w.as_ref().map(|w| w.rect).unwrap_or_default();
        let h = w.as_ref().map_or(o.pencere, |w| w.hwnd);
        match (e, w) {
            (Some(e), Some(w)) if !degistirici && !bayat => {
                let (x, y) = (x - w.rect.x, y - w.rect.y);
                self.ekle(h, Adim::Tikla { oge: Oge::yeni(&e), dugme, adet: 1, x, y, en: w.rect.w, boy: w.rect.h });
            }
            _ if degistirici => self.elle(Neden::Diger("Ctrl/Shift/Alt ile tıklama".into()), h),
            _ if bayat => self.elle(Neden::Diger("bilgisayar yavaşladığı için neye yapıldığı görülemeyen tıklama".into()), h),
            _ => self.elle(Neden::Diger("tanınmayan bir yere tıklama".into()), h),
        }
        self.basis = Some(Basis { an: o.an, dugme, x, y, pencere: o.pencere, adim: self.adimlar.len().checked_sub(1), rect });
    }

    fn birak(&mut self, dugme: Button, x: i32, y: i32) {
        let Some(b) = self.basis.as_ref().filter(|b| b.dugme == dugme) else { return };
        if (b.x - x).abs() <= 8 && (b.y - y).abs() <= 8 {
            return;
        }
        let (h, rect, adim) = (b.pencere, b.rect, b.adim);
        self.basis = None;
        // Surukleme: tik sanilip oynatilmasin.
        if adim.is_some_and(|i| i + 1 == self.adimlar.len() && matches!(self.adimlar[i].adim, Adim::Tikla { .. })) {
            self.adimlar.pop();
            let simdi = self.canli(h);
            // Yalniz pencereyi tasimak ya da boyutlandirmak isin parcasi sayilmaz.
            if simdi.is_none_or(|w| w.rect == rect) {
                self.elle(Neden::Diger("sürükleme".into()), h);
            }
        }
    }

    fn teker(&mut self, h: isize, yatay: i32, dikey: i32, x: i32, y: i32) {
        if self.kabuk(h) {
            return;
        }
        self.metni_bitir();
        let ayni = |t: &Teker| t.pencere == h && t.yatay.signum() == yatay.signum() && t.dikey.signum() == dikey.signum();
        match self.teker.as_mut().filter(|t| ayni(t)) {
            Some(t) => {
                t.yatay = t.yatay.saturating_add(yatay);
                t.dikey = t.dikey.saturating_add(dikey);
            }
            None => {
                self.tekeri_bitir();
                self.teker = Some(Teker { pencere: h, yatay, dikey, x, y });
            }
        }
    }

    fn tekeri_bitir(&mut self) {
        let Some(t) = self.teker.take() else { return };
        // Hassas carklar 120'den kucuk parcalar yollar.
        let adim = |v: i32| match v {
            0 => 0,
            v => ((v as f64 / 120.0).round() as i32).clamp(-100, 100) + if v.abs() < 60 { v.signum() } else { 0 },
        };
        let Some(w) = self.pencere(t.pencere) else { return };
        let (dx, dy) = (adim(t.yatay), adim(t.dikey));
        if (dx, dy) == (0, 0) {
            return;
        }
        self.ekle(t.pencere, Adim::Kaydir { dx, dy, x: t.x - w.rect.x, y: t.y - w.rect.y, en: w.rect.w, boy: w.rect.h });
    }

    // --- adimlar ---

    fn canli(&self, h: isize) -> Option<WindowInfo> {
        self.c.desktop.windows().ok()?.into_iter().find(|w| w.hwnd == h)
    }

    fn pencere(&mut self, h: isize) -> Option<WindowInfo> {
        if h == 0 {
            return None;
        }
        // Yer ve boyut tik anindaki olmali; kapandiysa son gorulen yeter.
        if let Some(w) = self.canli(h) {
            self.gorulen.insert(h, w);
        }
        self.gorulen.get(&h).cloned()
    }

    fn pencere_no(&mut self, h: isize) -> Option<usize> {
        if let Some(i) = self.pencereler.iter().position(|p| p.0 == h) {
            return Some(i);
        }
        let w = self.pencere(h).filter(|w| !w.exe.is_empty())?;
        let baslik = if sifre_benzeri_mi(&w.title) { String::new() } else { w.title };
        self.pencereler.push((h, Pencere { exe: w.exe, baslik }));
        Some(self.pencereler.len() - 1)
    }

    fn ekle(&mut self, h: isize, adim: Adim) {
        self.tekeri_bitir();
        let p = self.pencere_no(h);
        if p.is_none() && !matches!(adim, Adim::Elle { .. }) {
            return self.elle(Neden::Diger("tanınmayan bir pencerede işlem".into()), h);
        }
        if p.is_some() && self.adimlar.iter().rev().find_map(|k| k.p) != p && adim != Adim::Pencere {
            self.adimlar.push(Kayitli { p, adim: Adim::Pencere });
        }
        self.adimlar.push(Kayitli { p, adim });
    }

    fn elle(&mut self, neden: Neden, h: isize) {
        self.metni_bitir();
        self.tekeri_bitir();
        let p = self.pencere_no(h);
        if let (Neden::Tuslar(yeni), Some(Kayitli { p: q, adim: Adim::Elle { neden: Neden::Tuslar(t) } })) =
            (&neden, self.adimlar.last_mut())
        {
            if *q == p && t.len() < 200 {
                t.extend(yeni.iter().cloned());
                return;
            }
        }
        let ayni = |k: &Kayitli| k.p == p && matches!(&k.adim, Adim::Elle { neden: n } if *n == neden);
        if !self.adimlar.last().is_some_and(ayni) {
            self.ekle(h, Adim::Elle { neden });
        }
    }

    pub fn bitir(mut self, son: Bitis) -> Kayit {
        self.bekleyeni_at();
        self.metni_bitir();
        self.tekeri_bitir();
        // Is, bir pencereyi acmakla bitmis olabilir.
        if let Some(h) = self.son_on.filter(|h| self.ilk_on != Some(*h)) {
            let p = self.pencere_no(h);
            if p.is_some() && self.adimlar.iter().rev().find_map(|k| k.p) != p {
                self.ekle(h, Adim::Pencere);
            }
        }
        self.adimlar.truncate(EN_COK_ADIM);
        Kayit { pencereler: self.pencereler.into_iter().map(|p| p.1).collect(), adimlar: self.adimlar, atlanan: self.atlanan, son }
    }
}

/// Kuyrugu isler; kullanici bitirince, sure/adim dolunca ya da olay kacinca doner.
pub fn dongu(c: Cevre, rx: &Receiver<HamOlay>, durum: &KayitDurumu, dur: &AtomicBool, sure: Duration) -> Kayit {
    let son = Instant::now() + sure;
    let mut i = Isleyici::yeni(c);
    let mut son_olay = Instant::now();
    let bitis = loop {
        let dursun = dur.load(Ordering::SeqCst);
        let ara = if son_olay.elapsed() < Duration::from_secs(3) { SIK } else { SEYREK };
        let ara = if dursun { Duration::ZERO } else { ara.min(son.saturating_duration_since(Instant::now())) };
        let mut kapandi = false;
        match rx.recv_timeout(ara) {
            Ok(o) => {
                son_olay = Instant::now();
                i.isle(o);
                while !i.dolu() {
                    let Ok(o) = rx.try_recv() else { break };
                    i.isle(o);
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) if Instant::now() + PAY < son => break Bitis::Kayip,
            Err(RecvTimeoutError::Disconnected) => kapandi = true,
        }
        i.odak_bak(&|| durum.odak_no());
        if durum.kayip() {
            break Bitis::Kayip;
        }
        if dursun {
            break Bitis::Kullanici;
        }
        if i.dolu() {
            break Bitis::Adim;
        }
        if kapandi || Instant::now() >= son {
            break Bitis::Sure;
        }
    };
    i.bitir(bitis)
}
