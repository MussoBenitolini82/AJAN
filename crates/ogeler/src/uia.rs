//! UI Automation istemcisi. COM nesneleri yalniz isci parcaciklarinda (MTA) yasar.
//! Freefall (win/ax.rs, uia.rs) uzerinden uyarlandi, MIT.
use crate::isci::{Havuz, Iptal};
use crate::pencere::{bilgi, ekran, hwnd, icerik_pencereleri, kimlik_denetle, on_pencere, sinif, Fiziksel};
use crate::secim::{
    ad_kirp, ayni_metin, ayni_oge, deger_kirp, deger_okunur, eylemler, gorunen, rol, rol_adi, sec, Dugum,
};
use ortak::{Element, ElementAct, Elements, Error, Rect, Result, StopToken, WindowInfo};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::{BSTR, VARIANT};
use windows::Win32::Foundation::{E_ACCESSDENIED, E_INVALIDARG, POINT};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
};
use windows::Win32::System::Ole::SafeArrayDestroy;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::{GetAncestor, WindowFromPoint, GA_ROOT};

/// Dev bir agac (uzun sayfa, buyuk tablo) bellegi ve sureyi yemesin.
const EN_COK_DUGUM: usize = 6000;
const EN_DERIN: usize = 80;
/// Tek listede okunacak metin degeri; her biri ayri surecler arasi cagridir.
const EN_COK_DEGER: usize = 60;
/// Bir ogenin tam degeri sorulunca okunan en uzun metin.
const EN_UZUN_METIN: i32 = 20_000;
const TEK_OGE: Duration = Duration::from_millis(1500);
const EYLEM: Duration = Duration::from_secs(4);
/// Bundan kisa surede yalniz tek yol denenir; bos ya da yetersiz sonucu cagiran uzun sureyle yeniden sorar.
const TEK_YOL: Duration = Duration::from_millis(600);
/// Kalan sure bundan azsa yeni bir yola baslanmaz.
const EN_AZ: Duration = Duration::from_millis(60);
/// Tarayici penceresinin cevresini gezmeye ayrilan sure.
const CEVRE: Duration = Duration::from_millis(80);

/// Pencerenin agacina ulasma yollari, denenme sirasiyla.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Yol {
    /// Ust pencereden, ekranda olan her sey tek cagriyla.
    Tek,
    /// Gomulu tarayici penceresi tek cagriyla, cevresi parca parca. WinUI icindeki WebView2'de
    /// (WhatsApp) sayfa saglamken ust pencereden tek cagri ~3 sn takilip hata verir.
    Web,
    /// Diger gomulu icerik pencerelerinden (CoreWindow).
    Ic,
    /// Ekran disi budamasiz (WinUI/UWP yanlis bildirebilir).
    Genis,
    /// Dugum dugum: sure dolunca eldeki kalir.
    Parca,
}
const YOLLAR: [Yol; 5] = [Yol::Tek, Yol::Web, Yol::Ic, Yol::Genis, Yol::Parca];

/// Once ise yaradigi bilinen yol, sonra digerleri. Takilan yol verilen sureye uymaz ve ardindakilere
/// zaman birakmaz: yeniden denenmez.
fn sira(k: &Kayit, kisa: bool) -> Vec<Yol> {
    let ilk = k.yol.or(YOLLAR.into_iter().find(|y| Some(*y) != k.takilan)).unwrap_or(Yol::Tek);
    let kalan = YOLLAR.into_iter().filter(|y| *y != ilk && Some(*y) != k.takilan && !kisa);
    std::iter::once(ilk).chain(kalan).collect()
}

/// Agac aksadiysa buyugunu tek cagriyla istemek bosunadir; aksamadiysa parca parca gezmek yeni bir sey bulmaz.
fn denenir(y: Yol, aksadi: bool) -> bool {
    match y {
        Yol::Ic | Yol::Genis => !aksadi,
        Yol::Parca => aksadi,
        Yol::Tek | Yol::Web => true,
    }
}

/// Bir pencere icin hatirlananlar.
#[derive(Debug, Clone, Copy)]
struct Kayit {
    kimlik: (u32, u64),
    /// Son dolu listeyi veren yol.
    yol: Option<Yol>,
    /// Suresinde donmeyen yol.
    takilan: Option<Yol>,
    /// Uzun deneme yapildi: icerigi uyanmamis sayip yeniden istemeye gerek yok.
    denendi: bool,
}

type Agac = (Vec<Dugum>, Vec<IUIAutomationElement>);

#[derive(Default)]
struct Liste {
    ogeler: Vec<Element>,
    yol: Option<Yol>,
    /// Sayfasi henuz gelmemis: uzun denemeye deger.
    eksik: bool,
}

const ONBELLEK: [UIA_PROPERTY_ID; 18] = [
    UIA_ControlTypePropertyId,
    UIA_NamePropertyId,
    UIA_BoundingRectanglePropertyId,
    UIA_IsEnabledPropertyId,
    UIA_IsOffscreenPropertyId,
    UIA_IsPasswordPropertyId,
    UIA_HasKeyboardFocusPropertyId,
    UIA_IsKeyboardFocusablePropertyId,
    UIA_RuntimeIdPropertyId,
    UIA_IsInvokePatternAvailablePropertyId,
    UIA_IsTogglePatternAvailablePropertyId,
    UIA_IsSelectionItemPatternAvailablePropertyId,
    UIA_IsExpandCollapsePatternAvailablePropertyId,
    UIA_IsValuePatternAvailablePropertyId,
    UIA_IsGridItemPatternAvailablePropertyId,
    UIA_ExpandCollapseExpandCollapseStatePropertyId,
    UIA_ValueIsReadOnlyPropertyId,
    UIA_ProcessIdPropertyId,
];

fn hata(e: windows::core::Error) -> Error {
    let k = e.code().0 as u32;
    if k == UIA_E_TIMEOUT {
        Error::Timeout
    } else if k == UIA_E_ELEMENTNOTAVAILABLE || e.code() == E_INVALIDARG {
        Error::Stale("oge artik yok".into())
    } else if k == UIA_E_NOTSUPPORTED || k == UIA_E_INVALIDOPERATION {
        Error::Unsupported("oge bu eylemi kabul etmiyor".into())
    } else if k == UIA_E_ELEMENTNOTENABLED {
        Error::Blocked("oge devre disi".into())
    } else if e.code() == E_ACCESSDENIED {
        Error::Blocked("Windows bu uygulamaya erisime izin vermedi".into())
    } else {
        Error::Os(e.message())
    }
}

/// Bir iscinin COM dunyasi ve son gordugu canli ogeler.
struct Baglam {
    uia: IUIAutomation2,
    /// Butun alt agac, ekranda olanlar.
    agac: IUIAutomationCacheRequest,
    /// Ekran disi budamasiz kontrol gorunumu (WinUI/UWP yanlis offscreen bildiren kaplar icin).
    agac_genis: IUIAutomationCacheRequest,
    /// Yalniz ogenin kendisi.
    tek: IUIAutomationCacheRequest,
    /// Oge ve ekrandaki dogrudan cocuklari.
    katman: IUIAutomationCacheRequest,
    gorulen: HashMap<(isize, Vec<i32>), IUIAutomationElement>,
    // Alanlar sirayla birakilir: COM en son kapanir.
    _com: Mta,
    _dpi: Fiziksel,
}
struct Mta;
impl Drop for Mta {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

impl Baglam {
    fn kur() -> Result<Self> {
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok().map_err(hata)?;
            let com = Mta;
            let dpi = Fiziksel::new();
            let uia: IUIAutomation2 = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).map_err(hata)?;
            // Desen cagrilari kullanicinin odagini calmasin.
            uia.SetAutoSetFocus(false).map_err(hata)?;
            let istek = |kapsam: TreeScope| -> windows::core::Result<IUIAutomationCacheRequest> {
                let c = uia.CreateCacheRequest()?;
                for p in ONBELLEK {
                    c.AddProperty(p)?;
                }
                c.SetTreeScope(kapsam)?;
                Ok(c)
            };
            let agac = istek(TreeScope_Subtree).map_err(hata)?;
            let agac_genis = istek(TreeScope_Subtree).map_err(hata)?;
            let tek = istek(TreeScope_Element).map_err(hata)?;
            let katman = istek(TreeScope(TreeScope_Element.0 | TreeScope_Children.0)).map_err(hata)?;
            // Ekran disi dugumler hic tasinmaz. Parola alani suzulmez: altinin atlanmasi ona bagli.
            let suzgec = || -> windows::core::Result<IUIAutomationCondition> {
                let gorunur = uia.CreatePropertyCondition(UIA_IsOffscreenPropertyId, &VARIANT::from(false))?;
                let parola = uia.CreatePropertyCondition(UIA_IsPasswordPropertyId, &VARIANT::from(true))?;
                uia.CreateAndCondition(&uia.ControlViewCondition()?, &uia.CreateOrCondition(&gorunur, &parola)?)
            };
            agac.SetTreeFilter(&suzgec().map_err(hata)?).map_err(hata)?;
            katman.SetTreeFilter(&suzgec().map_err(hata)?).map_err(hata)?;
            agac_genis.SetTreeFilter(&uia.ControlViewCondition().map_err(hata)?).map_err(hata)?;
            Ok(Self { uia, agac, agac_genis, tek, katman, gorulen: HashMap::new(), _com: com, _dpi: dpi })
        }
    }

    /// Yanit vermeyen uygulamada UIA'nin kendisi de vazgecsin ki isci geri kazanilsin.
    fn sure(&self, sure: Duration) {
        let ms = sure.as_millis().clamp(50, 20_000) as u32;
        unsafe {
            let _ = self.uia.SetConnectionTimeout(ms);
            let _ = self.uia.SetTransactionTimeout(ms);
        }
    }

    fn calisma_kimligi(&self, e: &IUIAutomationElement) -> Result<Vec<i32>> {
        let yok = || Error::Stale("ogenin kimligi yok".into());
        unsafe {
            let dizi = e.GetRuntimeId().map_err(hata)?;
            if dizi.is_null() {
                return Err(yok());
            }
            let mut p: *mut i32 = std::ptr::null_mut();
            let n = self.uia.IntSafeArrayToNativeArray(dizi, &mut p);
            let _ = SafeArrayDestroy(dizi);
            let n = n.map_err(hata)?;
            if p.is_null() {
                return Err(yok());
            }
            let v = std::slice::from_raw_parts(p, n.max(0) as usize).to_vec();
            CoTaskMemFree(Some(p as *const _));
            if v.is_empty() {
                return Err(yok());
            }
            Ok(v)
        }
    }

    /// Verilen pencerelerin agaci, agac sirasinda. Pencere basina tek surecler arasi cagri.
    fn gez(&self, kokler: &[isize], istek: &IUIAutomationCacheRequest, son: Instant) -> Result<Agac> {
        let (mut d, mut e) = (Vec::new(), Vec::new());
        let mut sorun = None;
        for h in kokler {
            self.sure(son.saturating_duration_since(Instant::now()));
            match unsafe { self.uia.ElementFromHandleBuildCache(hwnd(*h), istek) } {
                Ok(kok) => topla(kok, None, 0, &mut d, &mut e),
                Err(x) => sorun = Some(hata(x)),
            }
        }
        match sorun {
            Some(x) if d.is_empty() => Err(x),
            _ => Ok((d, e)),
        }
    }

    /// Ust pencereden baslayip dugum dugum iner; sayfaya hic rastlamazsa gomulu iceriklerden surer.
    /// `once`: baska yoldan gelmis dugumler. Ayni kimlik ikinci kez alinmaz: WebView2 sayfasi agacta
    /// hem XAML ogesinin hem kendi penceresinin altinda gorunur.
    fn gez_parca(&self, h: isize, once: Agac, son: Instant) -> Result<Agac> {
        let kalan = || son.saturating_duration_since(Instant::now());
        let (mut d, mut e) = once;
        let mut gorulen: HashSet<Vec<i32>> = e.iter().filter_map(|x| self.calisma_kimligi(x).ok()).collect();
        let cocuk = |x: &IUIAutomationElement| -> Vec<IUIAutomationElement> {
            self.sure(kalan());
            let Ok(c) = (unsafe { x.BuildUpdatedCache(&self.katman).and_then(|x| x.GetCachedChildren()) }) else {
                return Vec::new();
            };
            (0..unsafe { c.Length() }.unwrap_or(0)).filter_map(|i| unsafe { c.GetElement(i) }.ok()).collect()
        };
        let mut sorun = None;
        let mut in_ = |h: isize, d: &mut Vec<Dugum>, e: &mut Vec<IUIAutomationElement>| {
            self.sure(kalan());
            match unsafe { self.uia.ElementFromHandleBuildCache(hwnd(h), &self.tek) } {
                Ok(k) => {
                    let ilk_kez = |x: &IUIAutomationElement| self.calisma_kimligi(x).map_or(true, |i| gorulen.insert(i));
                    yay(k, dugum, cocuk, ilk_kez, || !kalan().is_zero(), d, e)
                }
                Err(x) => sorun = Some(hata(x)),
            }
        };
        in_(h, &mut d, &mut e);
        if bos_belge(&d) {
            for c in icerik_pencereleri(h).1 {
                if !kalan().is_zero() {
                    in_(c, &mut d, &mut e);
                }
            }
        }
        match sorun {
            Some(x) if d.is_empty() => Err(x),
            _ => Ok((d, e)),
        }
    }

    fn gez_web(&self, h: isize, son: Instant) -> Result<Agac> {
        let web = icerik_pencereleri(h).0;
        if web.is_empty() {
            return Ok(Default::default());
        }
        let sayfa = self.gez(&web, &self.agac, son)?;
        // Cevresi (baslik dugmeleri) sayfayi bekletmesin.
        self.gez_parca(h, sayfa, son.min(Instant::now() + CEVRE))
    }

    fn yoldan(&self, h: isize, yol: Yol, son: Instant) -> Result<Agac> {
        match yol {
            Yol::Tek => self.gez(&[h], &self.agac, son),
            Yol::Web => self.gez_web(h, son),
            Yol::Ic => self.gez(&icerik_pencereleri(h).1, &self.agac, son),
            Yol::Genis => self.gez(&[h], &self.agac_genis, son),
            Yol::Parca => self.gez_parca(h, Default::default(), son),
        }
    }

    fn sakla(&mut self, h: isize, id: &[i32], e: &IUIAutomationElement) {
        if self.gorulen.len() > 4 * EN_COK_DUGUM {
            self.gorulen.clear();
        }
        self.gorulen.insert((h, id.to_vec()), e.clone());
    }

    /// `kisa`: yalniz bir yol denenir.
    fn listele(
        &mut self,
        w: &WindowInfo,
        limit: usize,
        son: Instant,
        kisa: bool,
        bilinen: Kayit,
    ) -> Result<Liste> {
        let canli = bilgi(w.hwnd);
        kimlik_denetle((w.pid, w.start_time), canli.as_ref())?;
        let alan = canli.map(|c| c.rect).unwrap_or_default();
        let kalan = || son.saturating_duration_since(Instant::now());
        let cls = sinif(hwnd(w.hwnd));
        let web = cls.starts_with("Chrome_") || !icerik_pencereleri(w.hwnd).0.is_empty();
        let kabuk = cls.starts_with("ApplicationFrameWindow") || cls.starts_with("WinUIDesktopWin32WindowClass");
        // Sayfasi gelmemis tarayici/WebView2 penceresinde baslik dugmeleri doner: bir kez uzun denemeye deger.
        let zayif = |d: &[Dugum], n: usize| n == 0 || (web && !bilinen.denendi && bos_belge(d));
        let mut uyandir = !bilinen.denendi;
        let mut aksadi = bilinen.takilan.is_some();
        let mut sorun = bilinen.takilan.map(|_| Error::Timeout);
        let mut en_iyi: (Agac, Vec<(usize, Rect)>, Option<Yol>) = Default::default();
        let mut yollar = VecDeque::from(sira(&bilinen, kisa));
        while let Some(yol) = yollar.pop_front() {
            if Some(yol) != bilinen.yol && !denenir(yol, aksadi) {
                continue;
            }
            if kalan() < EN_AZ {
                sorun = Some(Error::Timeout);
                break;
            }
            // Takilan bir yol ardindakilere de sure birakir.
            let pay = if kisa || yol == Yol::Parca { 1.0 } else { 0.5 };
            match self.yoldan(w.hwnd, yol, Instant::now() + kalan().mul_f32(pay)) {
                Err(x) => {
                    aksadi = true;
                    sorun = Some(x);
                }
                Ok((d, e)) => {
                    let secilen = sec(&d, alan, ekran(), limit);
                    let eksik = zayif(&d, secilen.len());
                    if secilen.len() > en_iyi.1.len() {
                        en_iyi = ((d, e), secilen, Some(yol));
                    }
                    if !eksik {
                        break;
                    }
                    // Chromium ve WinUI/UWP agacini ilk soruda kurmaya baslar: ayni yola bir sans daha.
                    if uyandir && !kisa && (web || kabuk) && kalan() > Duration::from_millis(500) {
                        uyandir = false;
                        std::thread::sleep(Duration::from_millis(250));
                        yollar.push_front(yol);
                    }
                }
            }
        }
        let ((d, e), secilen, yol) = en_iyi;
        let eksik = kisa && zayif(&d, secilen.len());
        // Bir yol yanit vermediyse "oge yok" denemez.
        if let (true, Some(x)) = (secilen.is_empty(), sorun) {
            return Err(x);
        }
        self.gorulen.retain(|k, _| k.0 != w.hwnd);
        let mut out: Vec<Element> = Vec::with_capacity(secilen.len());
        let mut tekrar: Vec<Vec<i32>> = Vec::new();
        let mut deger = 0;
        for (i, r) in secilen {
            // Cagiranin suresi dolarsa hepsi kaybolur: eldeki verilir.
            if kalan().is_zero() && !out.is_empty() {
                break;
            }
            let Ok(id) = self.calisma_kimligi(&e[i]) else { continue };
            // Ayni kimlikli iki oge guvenle yeniden bulunamaz: refind agacta arayip belirsiz der.
            if self.gorulen.contains_key(&(w.hwnd, id.clone())) {
                tekrar.push(id.clone());
            }
            self.sakla(w.hwnd, &id, &e[i]);
            let mut o = oge(&d[i], w.hwnd, id, r);
            o.no = out.len() as u32 + 1;
            if deger < EN_COK_DEGER && deger_okunur(&d[i]) && kalan() > Duration::from_millis(60) {
                self.sure(kalan().mul_f32(0.5));
                o.value = deger_oku(&e[i]);
                deger += 1;
            } else if d[i].odakli && !d[i].parola && kalan() > Duration::from_millis(60) {
                // Yeni Not Defteri gibi duzenleyiciler metni yalniz TextPattern ile verir.
                self.sure(kalan().mul_f32(0.5));
                o.value = metin_oku(&e[i]);
            }
            out.push(o);
        }
        for id in tekrar {
            self.gorulen.remove(&(w.hwnd, id));
        }
        Ok(Liste { ogeler: out, yol, eksik })
    }

    /// Ogeyi canli bulur: once elde tutulan baglantidan (tek cagri), olmazsa agacta kimlikle arayarak.
    fn bul(&mut self, o: &Element, k: Kayit, son: Instant) -> Result<(Element, IUIAutomationElement)> {
        let canli = bilgi(o.hwnd);
        // Surec denetimi pencerededir: magaza uygulamasinin ogeleri baska (icteki) surecten gelir.
        kimlik_denetle(k.kimlik, canli.as_ref())?;
        let alan = canli.map(|c| c.rect).unwrap_or_default();
        let anahtar = (o.hwnd, o.runtime_id.clone());
        let mut aday = None;
        if let Some(e) = self.gorulen.get(&anahtar) {
            if let Ok(e) = unsafe { e.BuildUpdatedCache(&self.tek) } {
                if self.calisma_kimligi(&e).is_ok_and(|id| id == o.runtime_id) {
                    aday = Some((dugum(&e, None), e));
                }
            }
        }
        if aday.as_ref().is_none_or(|(d, _)| !ayni_oge(o, d) || gorunen(d, alan, ekran()).is_none()) {
            self.gorulen.remove(&anahtar);
            let kalan = || son.saturating_duration_since(Instant::now());
            let mut sorun = None;
            aday = None;
            for yol in sira(&k, false) {
                if (Some(yol) != k.yol && !denenir(yol, k.takilan.is_some())) || kalan() < EN_AZ {
                    continue;
                }
                let (d, e) = match self.yoldan(o.hwnd, yol, Instant::now() + kalan().mul_f32(0.6)) {
                    Ok(a) => a,
                    Err(x) => {
                        sorun.get_or_insert(x);
                        continue;
                    }
                };
                let mut eslesen =
                    d.into_iter().zip(e).filter(|(_, e)| self.calisma_kimligi(e).is_ok_and(|i| i == o.runtime_id));
                aday = eslesen.next();
                if eslesen.next().is_some() {
                    return Err(Error::Stale("ayni kimlikte birden cok oge var".into()));
                }
                if aday.is_some() {
                    break;
                }
            }
            if let (None, Some(x)) = (&aday, sorun) {
                return Err(x);
            }
        }
        // Arama sureyi kisa birakir; yavas uygulamada deger ve parola sorusu bosuna dusmesin.
        self.sure(son.saturating_duration_since(Instant::now()));
        let Some((d, e)) = aday else { return Err(Error::Stale("oge artik ekranda yok".into())) };
        if !ayni_oge(o, &d) {
            return Err(Error::Stale("ogenin adi veya turu degismis".into()));
        }
        let Some(r) = gorunen(&d, alan, ekran()) else {
            return Err(Error::Stale("oge artik gorunmuyor".into()));
        };
        let mut yeni = oge(&d, o.hwnd, o.runtime_id.clone(), r);
        yeni.no = o.no;
        if deger_okunur(&d) {
            yeni.value = deger_oku(&e);
        }
        self.sakla(o.hwnd, &o.runtime_id, &e);
        Ok((yeni, e))
    }

    /// Parola alaninin ic parcasi geldiyse alanin kendisi; boylece icerik hic okunmaz.
    fn parola_ustu(&self, e: IUIAutomationElement) -> IUIAutomationElement {
        let Ok(gezgin) = (unsafe { self.uia.ControlViewWalker() }) else { return e };
        let mut u = e.clone();
        for _ in 0..4 {
            if parola_mi(&u) {
                return u;
            }
            let Ok(ust) = (unsafe { gezgin.GetParentElementBuildCache(&u, &self.tek) }) else { break };
            u = ust;
        }
        e
    }

    /// Nokta ve odak sorularinin ortak sonu. `no` 0'dir: bir listeye ait degil.
    fn tek_oge(&mut self, h: isize, alan: Rect, e: IUIAutomationElement) -> Result<Option<Element>> {
        let e = self.parola_ustu(e);
        let d = dugum(&e, None);
        let Some(r) = gorunen(&d, alan, ekran()) else { return Ok(None) };
        let id = self.calisma_kimligi(&e)?;
        self.sakla(h, &id, &e);
        let mut o = oge(&d, h, id, r);
        if deger_okunur(&d) {
            o.value = deger_oku(&e);
        }
        Ok(Some(o))
    }

    fn uygula(
        &mut self,
        o: &Element,
        k: Kayit,
        act: ElementAct,
        metin: Option<&str>,
        basla: impl Fn() -> Result<()>,
    ) -> Result<()> {
        let (canli, e) = self.bul(o, k, Instant::now() + EYLEM.mul_f32(0.8))?;
        self.sure(EYLEM);
        if !canli.enabled {
            return Err(Error::Blocked("oge devre disi".into()));
        }
        if act == ElementAct::SetValue {
            return yaz(&canli, &e, metin, basla);
        }
        if !canli.acts.contains(&act) {
            return Err(Error::Unsupported("oge bu eylemi kabul etmiyor".into()));
        }
        unsafe {
            match act {
                ElementAct::Invoke => {
                    let p: IUIAutomationInvokePattern = e.GetCurrentPatternAs(UIA_InvokePatternId).map_err(hata)?;
                    basla()?;
                    p.Invoke()
                }
                ElementAct::Toggle => {
                    let p: IUIAutomationTogglePattern = e.GetCurrentPatternAs(UIA_TogglePatternId).map_err(hata)?;
                    basla()?;
                    p.Toggle()
                }
                ElementAct::Select => {
                    let p: IUIAutomationSelectionItemPattern =
                        e.GetCurrentPatternAs(UIA_SelectionItemPatternId).map_err(hata)?;
                    basla()?;
                    p.Select()
                }
                ElementAct::Expand | ElementAct::Collapse => {
                    let p: IUIAutomationExpandCollapsePattern =
                        e.GetCurrentPatternAs(UIA_ExpandCollapsePatternId).map_err(hata)?;
                    basla()?;
                    if act == ElementAct::Expand {
                        p.Expand()
                    } else {
                        p.Collapse()
                    }
                }
                ElementAct::Focus | ElementAct::SetValue => {
                    basla()?;
                    e.SetFocus()
                }
            }
        }
        .map_err(hata)
    }
}

fn yaz(canli: &Element, e: &IUIAutomationElement, metin: Option<&str>, basla: impl Fn() -> Result<()>) -> Result<()> {
    let metin = metin.ok_or_else(|| Error::Unsupported("yazilacak metin verilmedi".into()))?;
    let parola = || unsafe { e.CurrentIsPassword() }.map_or(true, |b| b.as_bool());
    if canli.password || parola() {
        return Err(Error::Blocked("parola alanina yazilmaz".into()));
    }
    let p: IUIAutomationValuePattern = unsafe { e.GetCurrentPatternAs(UIA_ValuePatternId) }
        .map_err(|_| Error::Unsupported("oge metin kabul etmiyor".into()))?;
    if unsafe { p.CurrentIsReadOnly() }.map_or(true, |b| b.as_bool()) {
        return Err(Error::Blocked("alan salt okunur".into()));
    }
    basla()?;
    unsafe { p.SetValue(&BSTR::from(metin)) }.map_err(hata)?;
    // Uygulama degeri gecikmeli isleyebilir (Chromium): kisa sure geri okunur.
    let son = Instant::now() + Duration::from_millis(600);
    loop {
        if parola() {
            return Err(Error::Blocked("alan parola alanina donustu".into()));
        }
        if unsafe { p.CurrentValue() }.is_ok_and(|v| ayni_metin(&v.to_string(), metin)) {
            return Ok(());
        }
        if Instant::now() >= son {
            return Err(Error::Stale("metin gonderildi ama alanda ayni metin gorunmuyor".into()));
        }
        std::thread::sleep(Duration::from_millis(40));
    }
}

fn oge(d: &Dugum, h: isize, id: Vec<i32>, r: Rect) -> Element {
    Element {
        no: 0,
        role: rol_adi(d).into(),
        name: d.ad.clone(),
        value: None,
        rect: r,
        enabled: d.etkin,
        focused: d.odakli,
        password: d.parola,
        hwnd: h,
        runtime_id: id,
        acts: eylemler(d),
    }
}

/// Cagiran `deger_okunur` ile parolayi elemis olmali.
fn ham_deger(e: &IUIAutomationElement) -> Option<String> {
    let v = unsafe { e.GetCurrentPropertyValue(UIA_ValueValuePropertyId) }.ok()?;
    Some(BSTR::try_from(&v).ok()?.to_string())
}

fn deger_oku(e: &IUIAutomationElement) -> Option<String> {
    ham_deger(e).map(|v| deger_kirp(&v))
}

/// Odaktaki duzenleyicinin metninin basi. Cagiran parolayi elemis olmali.
fn metin_oku(e: &IUIAutomationElement) -> Option<String> {
    ham_metin(e, 400).map(|s| deger_kirp(&s))
}

fn ham_metin(e: &IUIAutomationElement, sinir: i32) -> Option<String> {
    let p: IUIAutomationTextPattern = unsafe { e.GetCurrentPatternAs(UIA_TextPatternId) }.ok()?;
    let s = unsafe { p.DocumentRange().ok()?.GetText(sinir) }.ok()?;
    Some(s.to_string())
}

/// Bilinmiyorsa parola say.
fn parola_mi(e: &IUIAutomationElement) -> bool {
    unsafe { e.CachedIsPassword() }.map_or(true, |b| b.as_bool())
}

fn dugum(e: &IUIAutomationElement, ust: Option<usize>) -> Dugum {
    unsafe {
        let var = |p| e.GetCachedPropertyValue(p).ok().and_then(|v| bool::try_from(&v).ok()).unwrap_or(false);
        let r = e.CachedBoundingRectangle().unwrap_or_default();
        let acilir = var(UIA_IsExpandCollapsePatternAvailablePropertyId)
            .then(|| e.GetCachedPropertyValue(UIA_ExpandCollapseExpandCollapseStatePropertyId).ok())
            .flatten()
            .and_then(|v| i32::try_from(&v).ok());
        Dugum {
            ust,
            tip: e.CachedControlType().map_or(0, |t| t.0),
            ad: e.CachedName().map(|s| ad_kirp(&s.to_string())).unwrap_or_default(),
            rect: Rect { x: r.left, y: r.top, w: r.right.saturating_sub(r.left), h: r.bottom.saturating_sub(r.top) },
            etkin: e.CachedIsEnabled().is_ok_and(|b| b.as_bool()),
            odakli: e.CachedHasKeyboardFocus().is_ok_and(|b| b.as_bool()),
            odaklanir: e.CachedIsKeyboardFocusable().is_ok_and(|b| b.as_bool()),
            parola: parola_mi(e),
            disarida: e.CachedIsOffscreen().is_ok_and(|b| b.as_bool()),
            invoke: var(UIA_IsInvokePatternAvailablePropertyId),
            toggle: var(UIA_IsTogglePatternAvailablePropertyId),
            select: var(UIA_IsSelectionItemPatternAvailablePropertyId),
            acilir,
            deger: var(UIA_IsValuePatternAvailablePropertyId),
            salt_okunur: var(UIA_ValueIsReadOnlyPropertyId),
            izgara: var(UIA_IsGridItemPatternAvailablePropertyId),
        }
    }
}

/// Etkilesimli alt oge tasimayan saf yaprak UIA turleri.
fn yaprak_tur(tur: i32) -> bool {
    let t = UIA_CONTROLTYPE_ID(tur);
    // Text ve Image yaprak degildir: web basliklari ve resim baglantilari altinda link tasir.
    t == UIA_SeparatorControlTypeId || t == UIA_ThumbControlTypeId || t == UIA_ProgressBarControlTypeId
}

/// Bos alanli, odaksiz, parolasiz ve etkilesimsiz saf yaprak dugum listeye hic eklenmez.
fn atlanir_yaprak(d: &Dugum) -> bool {
    let t = UIA_CONTROLTYPE_ID(d.tip);
    !d.parola
        && !d.odakli
        && d.rect.is_empty()
        && (t == UIA_SeparatorControlTypeId || t == UIA_ThumbControlTypeId)
        && !d.invoke
        && !d.toggle
        && !d.select
        && d.acilir.is_none()
        && !d.deger
}

/// Alt dugumlere inilmeli mi? Parola, saf yaprak, kapali dugum ve derinlik siniri budanir.
fn inilir(d: &Dugum, derin: usize) -> bool {
    !d.parola
        && derin < EN_DERIN
        && !yaprak_tur(d.tip)
        && !(d.acilir == Some(ExpandCollapseState_Collapsed.0) && kapaliyken_bos(d.tip))
}

/// Kapali menu ve agac dalinin alti gorunmez. Kapali acilir kutu ve bolunmus dugme ise
/// yazi alanini ve dugmelerini gostermeyi surdurur.
fn kapaliyken_bos(tur: i32) -> bool {
    let t = UIA_CONTROLTYPE_ID(tur);
    t == UIA_MenuItemControlTypeId || t == UIA_TreeItemControlTypeId
}

/// Yerel onbellekte gezer; parola, saf yaprak ve kapali alt agaclara inmez.
fn topla(
    e: IUIAutomationElement,
    ust: Option<usize>,
    derin: usize,
    d: &mut Vec<Dugum>,
    out: &mut Vec<IUIAutomationElement>,
) {
    if d.len() >= EN_COK_DUGUM {
        return;
    }
    let yeni = dugum(&e, ust);
    if atlanir_yaprak(&yeni) {
        return;
    }
    let inis = inilir(&yeni, derin);
    let ben = d.len();
    d.push(yeni);
    let cocuklar = inis.then(|| unsafe { e.GetCachedChildren() }.ok()).flatten();
    out.push(e);
    if let Some(c) = cocuklar {
        for i in 0..unsafe { c.Length() }.unwrap_or(0) {
            if let Ok(x) = unsafe { c.GetElement(i) } {
                topla(x, Some(ben), derin + 1, d, out);
            }
        }
    }
}

/// Genislemesine gezer: sure dolunca ust duzeyler tamdir. `devam` false olunca yeni cocuk sorulmaz.
fn yay<T>(
    kok: T,
    dugum: impl Fn(&T, Option<usize>) -> Dugum,
    cocuk: impl Fn(&T) -> Vec<T>,
    mut ilk_kez: impl FnMut(&T) -> bool,
    devam: impl Fn() -> bool,
    d: &mut Vec<Dugum>,
    out: &mut Vec<T>,
) {
    let mut kuyruk = VecDeque::from([(kok, None, 0)]);
    while let Some((e, ust, derin)) = kuyruk.pop_front() {
        if d.len() >= EN_COK_DUGUM {
            return;
        }
        let yeni = dugum(&e, ust);
        if atlanir_yaprak(&yeni) || !ilk_kez(&e) {
            continue;
        }
        if inilir(&yeni, derin) && devam() {
            kuyruk.extend(cocuk(&e).into_iter().map(|c| (c, Some(d.len()), derin + 1)));
        }
        d.push(yeni);
        out.push(e);
    }
}

/// Icinde bir sey olan belge yok: erisilebilirlik agaci henuz kurulmamis olabilir.
fn bos_belge(d: &[Dugum]) -> bool {
    !d.iter().any(|x| x.ust.is_some_and(|u| rol(&d[u]) == Some("document")))
}

/// UI Automation ile oge listesi ve fareyi oynatmayan eylemler.
pub struct UiaElements {
    havuz: Havuz<Baglam>,
    /// Verilen ogelerin pencereleri hangi surecindi (Element'te bu bilgi yok) ve agaci hangi yoldan geldi.
    kimlikler: Arc<Mutex<HashMap<isize, Kayit>>>,
    /// Yalniz testler kendi penceresine dokunabilir.
    kendim: bool,
}
impl Default for UiaElements {
    fn default() -> Self {
        Self::new()
    }
}

impl UiaElements {
    pub fn new() -> Self {
        Self { havuz: Havuz::new(Baglam::kur), kimlikler: Arc::default(), kendim: false }
    }
    #[cfg(test)]
    pub(crate) fn test_icin() -> Self {
        Self { kendim: true, ..Self::new() }
    }

    #[cfg(test)]
    pub(crate) fn yol_sec(&self, w: &WindowInfo, ad: &str) {
        self.kaydet(w);
        let yol = YOLLAR.into_iter().find(|y| format!("{y:?}") == ad);
        self.kimlikler.lock().unwrap().get_mut(&w.hwnd).unwrap().yol = Some(yol.unwrap());
    }

    /// Ajan kendi arayuzunu (ornegin onay penceresini) goremez ve ona basamaz.
    fn kendi_degil(&self, pid: u32) -> Result<()> {
        if pid == std::process::id() && !self.kendim {
            return Err(Error::Blocked("ajanin kendi penceresi".into()));
        }
        Ok(())
    }

    /// Pencereyi kaydeder; ilk kez goruluyorsa true.
    fn kaydet(&self, w: &WindowInfo) -> bool {
        let mut k = self.kimlikler.lock().unwrap_or_else(|e| e.into_inner());
        if k.len() > 500 {
            k.clear();
        }
        let kimlik = (w.pid, w.start_time);
        if k.get(&w.hwnd).is_some_and(|x| x.kimlik == kimlik) {
            return false;
        }
        k.insert(w.hwnd, Kayit { kimlik, yol: None, takilan: None, denendi: false });
        true
    }

    fn kayit(&self, h: isize) -> Result<Kayit> {
        let k = self.kimlikler.lock().unwrap_or_else(|e| e.into_inner()).get(&h).copied();
        let k = k.ok_or_else(|| Error::Stale("bu pencere henuz listelenmedi".into()))?;
        self.kendi_degil(k.kimlik.0)?;
        Ok(k)
    }
}

impl Elements for UiaElements {
    fn list(&self, window: &WindowInfo, limit: usize, budget: Duration) -> Result<Vec<Element>> {
        self.kendi_degil(window.pid)?;
        // Sonucun cagirana yetismesi icin ic sure biraz daha kisa.
        let ic_sure = budget.mul_f32(0.9);
        self.kaydet(window);
        let bilinen = self.kayit(window.hwnd)?;
        let kisa = budget < TEK_YOL;
        let (bas, w) = (Instant::now(), window.clone());
        let mut r = self.havuz.calistir(budget, move |b, _| b.listele(&w, limit, Instant::now() + ic_sure, kisa, bilinen));
        // UIA yuk altinda gecici E_FAIL verebilir; okumak zararsizdir, kalan surede bir kez yinelenir.
        let kalan = budget.saturating_sub(bas.elapsed());
        if matches!(r, Err(Error::Os(_))) && kalan > EN_AZ {
            let w = window.clone();
            r = self.havuz.calistir(kalan, move |b, _| b.listele(&w, limit, Instant::now() + kalan.mul_f32(0.9), kisa, bilinen));
        }
        let mut hepsi = self.kimlikler.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(k) = hepsi.get_mut(&window.hwnd).filter(|k| k.kimlik == bilinen.kimlik) {
            k.denendi |= !kisa;
            match &r {
                Ok(l) if !kisa && l.yol.is_some() => k.yol = l.yol,
                // Ilk yol donmedi: sonraki uzun deneme ondan baslamasin.
                Err(Error::Timeout) if kisa => {
                    k.takilan = Some(sira(&bilinen, true)[0]);
                    k.yol = k.yol.filter(|y| Some(*y) != k.takilan);
                }
                // Hicbiri olmadi: gecici bir tikanma olabilir, bastan baslanir.
                Err(Error::Timeout) => (k.yol, k.takilan) = (None, None),
                _ => {}
            }
        }
        drop(hepsi);
        match r? {
            l if l.eksik => Err(Error::Timeout),
            l => Ok(l.ogeler),
        }
    }

    fn refind(&self, element: &Element) -> Result<Element> {
        let k = self.kayit(element.hwnd)?;
        let o = element.clone();
        self.havuz.calistir(TEK_OGE, move |b, _| {
            b.sure(TEK_OGE);
            b.bul(&o, k, Instant::now() + TEK_OGE.mul_f32(0.9)).map(|x| x.0)
        })
    }

    fn full_value(&self, element: &Element) -> Result<Option<String>> {
        let k = self.kayit(element.hwnd)?;
        let o = element.clone();
        self.havuz.calistir(TEK_OGE, move |b, _| {
            b.sure(TEK_OGE);
            let (_, e) = b.bul(&o, k, Instant::now() + TEK_OGE.mul_f32(0.9))?;
            b.sure(TEK_OGE);
            let d = dugum(&e, None);
            if d.parola || unsafe { e.CurrentIsPassword() }.map_or(true, |p| p.as_bool()) {
                return Ok(None);
            }
            let v = if deger_okunur(&d) { ham_deger(&e) } else { ham_metin(&e, EN_UZUN_METIN) };
            Ok(v.filter(|v| v.encode_utf16().count() < EN_UZUN_METIN as usize))
        })
    }

    fn at_point(&self, x: i32, y: i32) -> Result<Option<Element>> {
        let p = POINT { x, y };
        // Asili pencere WindowFromPoint'i bekletebilir: o da iscide.
        let w = self.havuz.calistir(TEK_OGE, move |_, _| {
            let h = unsafe { GetAncestor(WindowFromPoint(p), GA_ROOT) };
            Ok(bilgi(h.0 as isize))
        })?;
        let Some(w) = w else { return Ok(None) };
        self.kendi_degil(w.pid)?;
        self.kaydet(&w);
        self.havuz.calistir(TEK_OGE, move |b, _| {
            b.sure(TEK_OGE);
            let e = unsafe { b.uia.ElementFromPointBuildCache(p, &b.tek) }.map_err(hata)?;
            // Araya baska pencere girdiyse oge yanlis pencereye yazilmasin.
            if unsafe { GetAncestor(WindowFromPoint(p), GA_ROOT) } != hwnd(w.hwnd) {
                return Err(Error::Stale("noktadaki pencere degisti".into()));
            }
            b.tek_oge(w.hwnd, w.rect, e)
        })
    }

    fn focused(&self) -> Result<Option<Element>> {
        let Some(w) = on_pencere() else { return Ok(None) };
        self.kendi_degil(w.pid)?;
        self.kaydet(&w);
        self.havuz.calistir(TEK_OGE, move |b, _| {
            b.sure(TEK_OGE);
            let e = unsafe { b.uia.GetFocusedElementBuildCache(&b.tek) }.map_err(hata)?;
            if on_pencere().is_none_or(|o| o.hwnd != w.hwnd) {
                return Err(Error::Stale("ondeki pencere degisti".into()));
            }
            b.tek_oge(w.hwnd, w.rect, e)
        })
    }

    fn focused_document_url(&self) -> Result<Option<(isize, String)>> {
        let Some(w) = on_pencere() else { return Ok(None) };
        self.kendi_degil(w.pid)?;
        self.havuz.calistir(TEK_OGE, move |b, _| {
            b.sure(TEK_OGE);
            let e = unsafe { b.uia.GetFocusedElementBuildCache(&b.tek) }.map_err(hata)?;
            if on_pencere().is_none_or(|o| o.hwnd != w.hwnd) {
                return Err(Error::Stale("ondeki pencere degisti".into()));
            }
            let Ok(gezgin) = (unsafe { b.uia.ControlViewWalker() }) else { return Ok(None) };
            let mut cur = e;
            for _ in 0..48 {
                if unsafe { cur.CachedControlType() }.is_ok_and(|t| t == UIA_DocumentControlTypeId) {
                    let url = unsafe { cur.GetCurrentPropertyValue(UIA_ValueValuePropertyId) }
                        .ok()
                        .and_then(|v| BSTR::try_from(&v).ok())
                        .map(|s| s.to_string().trim().chars().take(2048).collect::<String>())
                        .filter(|s| !s.is_empty());
                    return Ok(url.map(|s| (w.hwnd, s)));
                }
                let Ok(ust) = (unsafe { gezgin.GetParentElementBuildCache(&cur, &b.tek) }) else {
                    break;
                };
                cur = ust;
            }
            Ok(None)
        })
    }

    /// `Timeout` donerse eylem gonderilmis olabilir (or. dugme kutu acip bekliyor): yeniden bakmadan tekrarlama.
    fn act(&self, stop: &StopToken, element: &Element, act: ElementAct, text: Option<&str>) -> Result<()> {
        let devir = stop.epoch();
        stop.check()?;
        let k = self.kayit(element.hwnd)?;
        let (stop, o, metin) = (stop.clone(), element.clone(), text.map(str::to_owned));
        self.havuz.calistir(EYLEM, move |b, iptal: &Iptal| {
            b.sure(EYLEM);
            // Son an: durdurma, araya giren duraklama ve cagiranin vazgecmesi.
            let basla = || {
                stop.check()?;
                if stop.epoch() != devir {
                    return Err(Error::Paused);
                }
                iptal.basla()
            };
            b.uygula(&o, k, act, metin.as_deref(), basla)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sahte(pid: u32) -> (WindowInfo, Element) {
        let w = WindowInfo {
            hwnd: 4,
            pid,
            start_time: 7,
            exe: "a.exe".into(),
            title: "t".into(),
            rect: Rect::default(),
            foreground: false,
            elevated: false,
        };
        (w, oge(&Dugum::default(), 4, vec![1], Rect::default()))
    }

    #[test]
    fn kendi_penceremiz_engelli() {
        let (w, o) = sahte(std::process::id());
        let u = UiaElements::new();
        assert!(matches!(u.list(&w, 5, TEK_OGE), Err(Error::Blocked(_))));
        assert!(u.kaydet(&w) && !u.kaydet(&w));
        assert!(matches!(u.refind(&o), Err(Error::Blocked(_))));
        assert!(matches!(u.act(&StopToken::new(), &o, ElementAct::Invoke, None), Err(Error::Blocked(_))));
    }

    #[test]
    fn durdurma_once_gelir_ve_taninmayan_pencere_eskidir() {
        let (w, o) = sahte(1);
        let (u, t) = (UiaElements::new(), StopToken::new());
        assert!(matches!(u.act(&t, &o, ElementAct::Invoke, None), Err(Error::Stale(_))));
        assert!(matches!(u.refind(&o), Err(Error::Stale(_))));
        let r = u.list(&w, 5, Duration::from_secs(10)); // boyle pencere yok; sure olculmez
        assert!(matches!(r, Err(Error::Stale(_))), "{r:?}");
        t.stop();
        assert_eq!(u.act(&t, &o, ElementAct::Invoke, None), Err(Error::Stopped));
    }

    #[test]
    fn hata_esleme() {
        let k = |c: u32| hata(windows::core::HRESULT(c as i32).into());
        assert_eq!(k(UIA_E_TIMEOUT), Error::Timeout);
        assert!(matches!(k(UIA_E_ELEMENTNOTAVAILABLE), Error::Stale(_)));
        assert!(matches!(k(UIA_E_ELEMENTNOTENABLED), Error::Blocked(_)));
    }

    #[test]
    fn yol_sirasi() {
        let k = |yol, takilan| Kayit { kimlik: (1, 1), yol, takilan, denendi: false };
        assert_eq!(sira(&k(None, None), true), [Yol::Tek]);
        assert_eq!(sira(&k(Some(Yol::Parca), None), true), [Yol::Parca], "hatirlanan yol kisa surede de ilk");
        assert_eq!(sira(&k(None, None), false), YOLLAR);
        let v = sira(&k(Some(Yol::Ic), None), false);
        assert!(v[0] == Yol::Ic && v[1] == Yol::Tek && v.len() == YOLLAR.len());
        // Takilan yol hic denenmez.
        assert_eq!(sira(&k(None, Some(Yol::Tek)), false), YOLLAR[1..]);
        assert!(!sira(&k(Some(Yol::Web), Some(Yol::Tek)), false).contains(&Yol::Tek));
        assert!(!denenir(Yol::Parca, false) && denenir(Yol::Parca, true));
        assert!(!denenir(Yol::Genis, true) && denenir(Yol::Genis, false));
    }

    #[test]
    fn hatirlanan_yol_yalniz_ayni_surec_icindir() {
        let (w, _) = sahte(1);
        let u = UiaElements::new();
        assert!(u.kaydet(&w));
        let yaz = |f: fn(&mut Kayit)| f(u.kimlikler.lock().unwrap().get_mut(&w.hwnd).unwrap());
        yaz(|k| (k.yol, k.denendi) = (Some(Yol::Ic), true));
        assert!(!u.kaydet(&w), "nokta/odak sorusu kaydi silmez");
        assert_eq!(u.kayit(w.hwnd).unwrap().yol, Some(Yol::Ic));
        assert!(u.kaydet(&WindowInfo { start_time: 8, ..w.clone() }));
        let k = u.kayit(w.hwnd).unwrap();
        assert!(k.yol.is_none() && !k.denendi);
    }

    /// 0 -> 1..=3, her biri -> 10*n+1..=10*n+3
    #[test]
    fn parca_gezinti_sure_dolunca_eldekini_verir() {
        let cocuk = |n: &i32| if *n < 10 { (1..=3).map(|i| n * 10 + i).collect() } else { vec![] };
        let grup = |_: &i32, ust| Dugum { ust, tip: UIA_GroupControlTypeId.0, ..Default::default() };
        let gez = |izin: usize| {
            let (mut d, mut v, sayac) = (vec![], vec![], std::cell::Cell::new(0));
            let devam = || sayac.replace(sayac.get() + 1) < izin;
            yay(0, grup, cocuk, |_| true, devam, &mut d, &mut v);
            assert_eq!(d.len(), v.len());
            assert!(d.iter().enumerate().all(|(i, x)| x.ust.is_none_or(|u| u < i)));
            v
        };
        assert_eq!(gez(99).len(), 13);
        assert_eq!(gez(2), [0, 1, 2, 3, 11, 12, 13], "sorulan dallar tam, kalanlar yaprak");
        assert_eq!(gez(0), [0]);
        // Parola alaninin altina inilmez.
        let parola = |_: &i32, ust| Dugum { ust, parola: true, ..Default::default() };
        let (mut d, mut v) = (vec![], vec![]);
        yay(0, parola, cocuk, |_| true, || true, &mut d, &mut v);
        assert_eq!(v, [0]);
        // Iki yerde gorunen dal bir kez alinir.
        let (mut d, mut v, mut gorulen) = (vec![], vec![], HashSet::new());
        let cift = |n: &i32| if *n < 3 { vec![n + 1, 7] } else { vec![] };
        yay(0, grup, cift, |n| gorulen.insert(*n), || true, &mut d, &mut v);
        assert_eq!(v, [0, 1, 7, 2, 3]);
    }

    #[test]
    fn bos_belge_tanima() {
        let d = |ust, tip| Dugum { ust, tip, ..Default::default() };
        let mut v = vec![d(None, 50032), d(Some(0), 50030), d(Some(0), 50033)];
        assert!(bos_belge(&v));
        v.push(d(Some(1), 50020));
        assert!(!bos_belge(&v));
    }

    #[test]
    fn yaprak_tur_ve_budama_mantigi() {
        for yaprak in [
            UIA_SeparatorControlTypeId.0,
            UIA_ThumbControlTypeId.0,
            UIA_ProgressBarControlTypeId.0,
        ] {
            assert!(yaprak_tur(yaprak), "yaprak olmali: {yaprak}");
        }
        for kap in [
            UIA_DocumentControlTypeId.0,
            UIA_PaneControlTypeId.0,
            UIA_WindowControlTypeId.0,
            UIA_GroupControlTypeId.0,
            UIA_ListControlTypeId.0,
            UIA_ButtonControlTypeId.0,
            UIA_MenuItemControlTypeId.0,
            UIA_ListItemControlTypeId.0,
            UIA_EditControlTypeId.0,
            UIA_ComboBoxControlTypeId.0,
            UIA_TextControlTypeId.0,
            UIA_ImageControlTypeId.0,
        ] {
            assert!(!yaprak_tur(kap), "yaprak olmamali: {kap}");
        }

        let kap_dugum = Dugum { tip: UIA_GroupControlTypeId.0, ..Default::default() };
        assert!(inilir(&kap_dugum, 0));
        assert!(!inilir(&kap_dugum, EN_DERIN));
        assert!(!inilir(&Dugum { parola: true, ..kap_dugum.clone() }, 0));
        let kapali = |tip: i32| Dugum { tip, acilir: Some(ExpandCollapseState_Collapsed.0), ..Default::default() };
        assert!(inilir(&kapali(UIA_ComboBoxControlTypeId.0), 0), "kapali kutunun yazi alani gorunur kalir");
        assert!(inilir(&kapali(UIA_SplitButtonControlTypeId.0), 0));
        assert!(!inilir(&kapali(UIA_MenuItemControlTypeId.0), 0));
        assert!(!inilir(&kapali(UIA_TreeItemControlTypeId.0), 0));
        assert!(inilir(&Dugum { acilir: Some(ExpandCollapseState_Expanded.0), ..kap_dugum.clone() }, 0));
        assert!(inilir(&Dugum { tip: UIA_TextControlTypeId.0, ..Default::default() }, 0));
        assert!(!atlanir_yaprak(&Dugum { tip: UIA_TextControlTypeId.0, ..Default::default() }));

        let bos_metin = Dugum { tip: UIA_SeparatorControlTypeId.0, ..Default::default() };
        assert!(atlanir_yaprak(&bos_metin));
        assert!(!atlanir_yaprak(&Dugum { parola: true, ..bos_metin.clone() }));
        assert!(!atlanir_yaprak(&Dugum { odakli: true, ..bos_metin.clone() }));
        assert!(!atlanir_yaprak(&Dugum { invoke: true, ..bos_metin.clone() }));
        assert!(!atlanir_yaprak(&Dugum { rect: Rect { x: 0, y: 0, w: 10, h: 10 }, ..bos_metin }));
        assert!(!atlanir_yaprak(&Dugum { tip: UIA_ButtonControlTypeId.0, ..Default::default() }));
    }
}
