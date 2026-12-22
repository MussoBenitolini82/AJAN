//! UI Automation istemcisi. COM nesneleri yalniz isci parcaciklarinda (MTA) yasar.
//! Freefall (win/ax.rs, uia.rs) uzerinden uyarlandi, MIT.
use crate::isci::{Havuz, Iptal};
use crate::pencere::{bilgi, ekran, hwnd, kimlik_denetle, on_pencere, sinif, Fiziksel};
use crate::secim::{
    ad_kirp, ayni_metin, ayni_oge, deger_kirp, deger_okunur, eylemler, gorunen, rol, rol_adi, sec, Dugum,
};
use ortak::{Element, ElementAct, Elements, Error, Rect, Result, StopToken, WindowInfo};
use std::collections::HashMap;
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
const TEK_OGE: Duration = Duration::from_millis(1500);
const EYLEM: Duration = Duration::from_secs(4);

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
    /// Yalniz ogenin kendisi.
    tek: IUIAutomationCacheRequest,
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
            let tek = istek(TreeScope_Element).map_err(hata)?;
            // Ekran disi dugumler hic tasinmaz. Parola alani suzulmez: altinin atlanmasi ona bagli.
            let suzgec = || -> windows::core::Result<IUIAutomationCondition> {
                let gorunur = uia.CreatePropertyCondition(UIA_IsOffscreenPropertyId, &VARIANT::from(false))?;
                let parola = uia.CreatePropertyCondition(UIA_IsPasswordPropertyId, &VARIANT::from(true))?;
                uia.CreateAndCondition(&uia.ControlViewCondition()?, &uia.CreateOrCondition(&gorunur, &parola)?)
            };
            agac.SetTreeFilter(&suzgec().map_err(hata)?).map_err(hata)?;
            Ok(Self { uia, agac, tek, gorulen: HashMap::new(), _com: com, _dpi: dpi })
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

    /// Pencerenin ekrandaki dugumleri, agac sirasinda. Tek surecler arasi cagri.
    fn gez(&self, h: isize) -> Result<(Vec<Dugum>, Vec<IUIAutomationElement>)> {
        let kok = unsafe { self.uia.ElementFromHandleBuildCache(hwnd(h), &self.agac) }.map_err(hata)?;
        let (mut d, mut e) = (Vec::new(), Vec::new());
        topla(kok, None, 0, &mut d, &mut e);
        Ok((d, e))
    }

    fn sakla(&mut self, h: isize, id: &[i32], e: &IUIAutomationElement) {
        if self.gorulen.len() > 4 * EN_COK_DUGUM {
            self.gorulen.clear();
        }
        self.gorulen.insert((h, id.to_vec()), e.clone());
    }

    fn listele(&mut self, w: &WindowInfo, limit: usize, son: Instant, uyandir: bool) -> Result<Vec<Element>> {
        let canli = bilgi(w.hwnd);
        kimlik_denetle((w.pid, w.start_time), canli.as_ref())?;
        let alan = canli.map(|c| c.rect).unwrap_or_default();
        let kalan = || son.saturating_duration_since(Instant::now());
        self.sure(kalan());
        let (mut d, mut e) = self.gez(w.hwnd)?;
        // Chromium agacini ilk soruda kurmaya baslar: ilk seferde bos gelen belgeye bir sans daha.
        if uyandir && kalan() > Duration::from_millis(700) && bos_belge(&d) && sinif(hwnd(w.hwnd)).starts_with("Chrome")
        {
            std::thread::sleep(Duration::from_millis(300));
            self.sure(kalan());
            if let Ok(yeni) = self.gez(w.hwnd) {
                (d, e) = yeni;
            }
        }
        let secilen = sec(&d, alan, ekran(), limit);
        self.gorulen.retain(|k, _| k.0 != w.hwnd);
        let mut out: Vec<Element> = Vec::with_capacity(secilen.len());
        let mut tekrar: Vec<Vec<i32>> = Vec::new();
        let mut deger = 0;
        for (i, r) in secilen {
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
        Ok(out)
    }

    /// Ogeyi canli bulur: once elde tutulan baglantidan (tek cagri), olmazsa agacta kimlikle arayarak.
    fn bul(&mut self, o: &Element, kimlik: (u32, u64)) -> Result<(Element, IUIAutomationElement)> {
        let canli = bilgi(o.hwnd);
        // Surec denetimi pencerededir: magaza uygulamasinin ogeleri baska (icteki) surecten gelir.
        kimlik_denetle(kimlik, canli.as_ref())?;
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
            let (d, e) = self.gez(o.hwnd)?;
            let mut eslesen =
                d.into_iter().zip(e).filter(|(_, e)| self.calisma_kimligi(e).is_ok_and(|i| i == o.runtime_id));
            aday = eslesen.next();
            if eslesen.next().is_some() {
                return Err(Error::Stale("ayni kimlikte birden cok oge var".into()));
            }
        }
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
        kimlik: (u32, u64),
        act: ElementAct,
        metin: Option<&str>,
        basla: impl Fn() -> Result<()>,
    ) -> Result<()> {
        let (canli, e) = self.bul(o, kimlik)?;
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
fn deger_oku(e: &IUIAutomationElement) -> Option<String> {
    let v = unsafe { e.GetCurrentPropertyValue(UIA_ValueValuePropertyId) }.ok()?;
    Some(deger_kirp(&BSTR::try_from(&v).ok()?.to_string()))
}

/// Odaktaki duzenleyicinin metninin basi. Cagiran parolayi elemis olmali.
fn metin_oku(e: &IUIAutomationElement) -> Option<String> {
    let p: IUIAutomationTextPattern = unsafe { e.GetCurrentPatternAs(UIA_TextPatternId) }.ok()?;
    let s = unsafe { p.DocumentRange().ok()?.GetText(400) }.ok()?;
    Some(deger_kirp(&s.to_string()))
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

/// Icinde bir sey olan belge yok: erisilebilirlik agaci henuz kurulmamis olabilir.
fn bos_belge(d: &[Dugum]) -> bool {
    !d.iter().any(|x| x.ust.is_some_and(|u| rol(&d[u]) == Some("document")))
}

/// UI Automation ile oge listesi ve fareyi oynatmayan eylemler.
pub struct UiaElements {
    havuz: Havuz<Baglam>,
    /// hwnd -> (pid, start_time): verilen ogelerin pencereleri hangi surecindi. Element'te bu bilgi yok.
    kimlikler: Arc<Mutex<HashMap<isize, (u32, u64)>>>,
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
        let yeni = (w.pid, w.start_time);
        k.insert(w.hwnd, yeni) != Some(yeni)
    }

    fn kimlik(&self, h: isize) -> Result<(u32, u64)> {
        let k = self.kimlikler.lock().unwrap_or_else(|e| e.into_inner()).get(&h).copied();
        let k = k.ok_or_else(|| Error::Stale("bu pencere henuz listelenmedi".into()))?;
        self.kendi_degil(k.0)?;
        Ok(k)
    }
}

impl Elements for UiaElements {
    fn list(&self, window: &WindowInfo, limit: usize, budget: Duration) -> Result<Vec<Element>> {
        self.kendi_degil(window.pid)?;
        // Sonucun cagirana yetismesi icin ic sure biraz daha kisa.
        let ic_sure = budget.mul_f32(0.9);
        let ilk = self.kaydet(window);
        let w = window.clone();
        self.havuz.calistir(budget, move |b, _| b.listele(&w, limit, Instant::now() + ic_sure, ilk))
    }

    fn refind(&self, element: &Element) -> Result<Element> {
        let kimlik = self.kimlik(element.hwnd)?;
        let o = element.clone();
        self.havuz.calistir(TEK_OGE, move |b, _| {
            b.sure(TEK_OGE);
            b.bul(&o, kimlik).map(|x| x.0)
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
        let kimlik = self.kimlik(element.hwnd)?;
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
            b.uygula(&o, kimlik, act, metin.as_deref(), basla)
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
