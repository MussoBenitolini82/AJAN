//! Uygulama ve adres acma. Modelden gelen metin hicbir zaman yol, arguman ya da komut olmaz:
//! yalniz koddaki sabitlerle, App Paths ile ya da Baslat menusuyle eslesir.
//! DeskDive (win32/launcher.rs) uzerinden uyarlandi, MIT.
use crate::adlar::{acilan_pencere, ad_denetle, adres_denetle, app_paths_adi, bilinen, esle, Eslesme, Yer};
use crate::genis;
use crate::pencere::{exe_adi, on_pencere, pencereler, WinDesktop};
use ortak::{Desktop, Error, Result, WindowInfo};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows::core::{w, GUID, PCWSTR, PWSTR};
use windows::Win32::System::Com::{
    CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
};
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};
use windows::Win32::System::SystemInformation::{GetSystemDirectoryW, GetWindowsDirectoryW};
use windows::Win32::UI::Shell::{
    AssocQueryStringW, BHID_EnumItems, FOLDERID_CommonPrograms, FOLDERID_Programs, IEnumShellItems, IShellItem,
    SHCreateItemFromParsingName, SHGetKnownFolderPath, ShellExecuteExW, ASSOCF_NONE, ASSOCSTR_EXECUTABLE,
    KF_FLAG_DEFAULT, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, SIGDN, SIGDN_NORMALDISPLAY,
    SIGDN_PARENTRELATIVEPARSING,
};
use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, ASFW_ANY, SW_SHOWNORMAL};

/// Kabuk cagrisi (UAC sorusu dahil) en cok bu kadar beklenir.
const ACMA: Duration = Duration::from_secs(15);
/// Yeni pencere bu sure icinde beklenir; sonra var olan pencereye razi olunur.
const YENI: Duration = Duration::from_millis(700);
const SON: Duration = Duration::from_secs(4);
/// Baslat menusu / AppsFolder tarama onbellegi suresi.
const BASLAT_ONBELLEK_TTL: Duration = Duration::from_secs(120);

struct Com;
impl Com {
    fn new() -> Result<Self> {
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }.ok().map_err(os)?;
        Ok(Self)
    }
}
impl Drop for Com {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

fn os(e: windows::core::Error) -> Error {
    Error::Os(e.message())
}

/// Yalniz bu modulun urettigi dogrulanmis hedefleri acar; arguman alani hep bostur.
fn kabuk_ac(hedef: &str) -> Result<()> {
    let hedef = genis(hedef);
    let mut b = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        // Hatada ekrana kutu cikarma; parcacik bitmeden is tamamlansin.
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpVerb: w!("open"),
        lpFile: PCWSTR(hedef.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe {
        // On plan hakki bizdeyse acilan uygulamaya devret.
        let _ = AllowSetForegroundWindow(ASFW_ANY);
        ShellExecuteExW(&mut b).map_err(os)
    }
}

fn klasor(f: unsafe fn(Option<&mut [u16]>) -> u32) -> Result<PathBuf> {
    let mut buf = [0u16; 512];
    let n = unsafe { f(Some(&mut buf)) } as usize;
    if n == 0 || n >= buf.len() {
        return Err(Error::Os("Windows klasoru okunamadi".into()));
    }
    Ok(PathBuf::from(String::from_utf16_lossy(&buf[..n])))
}

fn exe_mi(p: &Path) -> bool {
    p.is_absolute() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")) && p.is_file()
}

fn app_paths(dosya: &str) -> Option<PathBuf> {
    let anahtar = genis(format!(r"Software\Microsoft\Windows\CurrentVersion\App Paths\{dosya}"));
    [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE].into_iter().find_map(|kok| {
        let mut buf = [0u16; 1024];
        let mut boy = size_of_val(&buf) as u32;
        let r = unsafe {
            let (a, v) = (PCWSTR(anahtar.as_ptr()), PCWSTR::null());
            RegGetValueW(kok, a, v, RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut boy))
        };
        r.ok().ok()?;
        let n = buf.iter().position(|c| *c == 0)?;
        let yol = PathBuf::from(String::from_utf16_lossy(&buf[..n]).trim().trim_matches('"'));
        exe_mi(&yol).then_some(yol)
    })
}

/// https adreslerini acan programin dosyasi.
fn tarayici() -> Option<PathBuf> {
    let mut buf = [0u16; 1024];
    let mut n = buf.len() as u32;
    let cikti = PWSTR(buf.as_mut_ptr());
    unsafe { AssocQueryStringW(ASSOCF_NONE, ASSOCSTR_EXECUTABLE, w!("https"), w!("open"), cikti, &mut n) }.ok().ok()?;
    let n = buf.iter().position(|c| *c == 0)?;
    let yol = PathBuf::from(String::from_utf16_lossy(&buf[..n]));
    exe_mi(&yol).then_some(yol)
}

#[derive(Clone)]
struct Kayit {
    ad: String,
    hedef: String,
}

unsafe fn kabuk_metni(p: PWSTR) -> String {
    let s = p.to_string().unwrap_or_default();
    CoTaskMemFree(Some(p.0.cast()));
    s
}

fn kisayollar(id: &GUID, out: &mut Vec<Kayit>) {
    let Ok(p) = (unsafe { SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None) }) else { return };
    let mut sira = vec![(PathBuf::from(unsafe { kabuk_metni(p) }), 0)];
    while let Some((dizin, derinlik)) = sira.pop() {
        let Ok(icerik) = std::fs::read_dir(dizin) else { continue };
        for g in icerik.flatten() {
            let (yol, Ok(tur)) = (g.path(), g.file_type()) else { continue };
            if tur.is_dir() && derinlik < 6 {
                sira.push((yol, derinlik + 1));
            } else if yol.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk")) && out.len() < 5000 {
                if let (Some(ad), Some(hedef)) = (yol.file_stem(), yol.to_str()) {
                    out.push(Kayit { ad: ad.to_string_lossy().into_owned(), hedef: hedef.to_owned() });
                }
            }
        }
    }
}

/// Magaza uygulamalarinin .lnk dosyasi yoktur; Baslat'in kendi listesinden (AppsFolder) alinir.
fn magaza_uygulamalari(out: &mut Vec<Kayit>) -> windows::core::Result<()> {
    unsafe {
        let kok: IShellItem = SHCreateItemFromParsingName(w!("shell:AppsFolder"), None)?;
        let liste: IEnumShellItems = kok.BindToHandler(None, &BHID_EnumItems)?;
        while out.len() < 10_000 {
            let mut bir = [None];
            let mut n = 0;
            if liste.Next(&mut bir, Some(&mut n)).is_err() || n == 0 {
                break;
            }
            let Some(i) = bir[0].take() else { break };
            let al = |t: SIGDN| i.GetDisplayName(t).map(|p| kabuk_metni(p)).unwrap_or_default();
            let (ad, id) = (al(SIGDN_NORMALDISPLAY), al(SIGDN_PARENTRELATIVEPARSING));
            // Paket kimligi "Aile!Uygulama" bicimindedir; gerisinin kisayolu zaten var.
            if !ad.is_empty() && id.contains('!') && !id.contains(['\\', '/', ':']) {
                out.push(Kayit { ad, hedef: format!(r"shell:AppsFolder\{id}") });
            }
        }
    }
    Ok(())
}

/// Baslat menusundeki uygulamalarin adlari (onbellekli).
pub fn uygulama_adlari() -> Vec<String> {
    // Magaza listesi COM ister; cagiran baska kipte actiysa onunki kullanilir.
    let _com = Com::new();
    baslat_menusu().into_iter().map(|k| k.ad).collect()
}

fn baslat_menusu() -> Vec<Kayit> {
    static ONBELLEK: std::sync::OnceLock<std::sync::Mutex<Option<(Instant, Vec<Kayit>)>>> =
        std::sync::OnceLock::new();
    let kilit = ONBELLEK.get_or_init(|| std::sync::Mutex::new(None));
    if let Ok(g) = kilit.lock() {
        if let Some((t, v)) = g.as_ref() {
            if t.elapsed() < BASLAT_ONBELLEK_TTL {
                return v.clone();
            }
        }
    }
    let mut v = Vec::new();
    kisayollar(&FOLDERID_Programs, &mut v);
    kisayollar(&FOLDERID_CommonPrograms, &mut v);
    // Eksik liste saklanmaz: iki dakika boyunca magaza uygulamalari bulunamazdi.
    if magaza_uygulamalari(&mut v).is_ok() {
        if let Ok(mut g) = kilit.lock() {
            *g = Some((Instant::now(), v.clone()));
        }
    }
    v
}

/// (acilacak hedef, beklenen exe'ler)
fn coz(ad: &str) -> Result<(String, Vec<String>)> {
    let yol = |p: PathBuf| p.to_string_lossy().into_owned();
    let mut adlar: &[&str] = &[ad];
    let mut beklenen: Vec<String> = Vec::new();
    let mut app = app_paths_adi(ad);
    if let Some((yer, exe)) = bilinen(ad) {
        beklenen = exe.iter().map(|e| e.to_string()).collect();
        let sabit = |p: PathBuf| {
            if exe_mi(&p) {
                Ok(yol(p))
            } else {
                Err(Error::NotFound(format!("{ad} bu bilgisayarda yok")))
            }
        };
        match yer {
            Yer::Sistem(d) => return Ok((sabit(klasor(GetSystemDirectoryW)?.join(d))?, beklenen)),
            Yer::Windows(d) => return Ok((sabit(klasor(GetWindowsDirectoryW)?.join(d))?, beklenen)),
            Yer::Adres(a) => return Ok((a.to_owned(), beklenen)),
            Yer::Tarayici => {
                let p = tarayici().ok_or_else(|| Error::NotFound("varsayilan tarayici bulunamadi".into()))?;
                return Ok((yol(p.clone()), vec![exe_adi(&yol(p))]));
            }
            Yer::Baslat(d, a) => {
                app = (!d.is_empty()).then(|| d.to_owned());
                adlar = a;
            }
        }
    }
    if let Some(p) = app.and_then(|a| app_paths(&a)) {
        let p = yol(p);
        beklenen.push(exe_adi(&p));
        return Ok((p, beklenen));
    }
    let kayitlar = baslat_menusu();
    let isimler: Vec<String> = kayitlar.iter().map(|k| k.ad.clone()).collect();
    let mut belirsiz = Vec::new();
    for a in adlar {
        match esle(a, &isimler) {
            Eslesme::Tek(i) => return Ok((kayitlar[i].hedef.clone(), beklenen)),
            Eslesme::Cok(v) => belirsiz.extend(v),
            Eslesme::Yok => {}
        }
    }
    Err(Error::NotFound(if belirsiz.is_empty() {
        format!("'{ad}' adli uygulama")
    } else {
        format!("'{ad}' belirsiz; adaylar: {}", belirsiz.join(", "))
    }))
}

pub(crate) fn uygulama(d: &WinDesktop, name: &str) -> Result<()> {
    let ad = ad_denetle(name)?;
    let once = pencereler()?;
    let a = ad.clone();
    let beklenen = d.havuz.calistir(ACMA, move |_, ip| {
        let _com = Com::new()?;
        let (hedef, beklenen) = coz(&a)?;
        ip.basla()?;
        kabuk_ac(&hedef)?;
        Ok(beklenen)
    })?;
    one_al(d, &once, &beklenen, &ad);
    Ok(())
}

pub(crate) fn adres(d: &WinDesktop, url: &str) -> Result<()> {
    let url = adres_denetle(url)?;
    let once = pencereler()?;
    let beklenen = d.havuz.calistir(ACMA, move |_, ip| {
        let _com = Com::new()?;
        let exe = tarayici().map(|p| exe_adi(&p.to_string_lossy()));
        ip.basla()?;
        kabuk_ac(&url)?;
        Ok(exe.into_iter().collect::<Vec<_>>())
    })?;
    one_al(d, &once, &beklenen, "");
    Ok(())
}

/// Acilan pencereyi bulup one almayi dener. Basarisizlik acmayi basarisiz kilmaz (yoksa ajan ikinci
/// kez acar); gercek durumu cagiran `foreground()` ile gorur.
/// Akilli yoklama: sabit uzun uyku yerine 35 ms aralikla yeni/on-plan pencereyi kontrol edip hazir
/// oldugu anda doner.
fn one_al(d: &WinDesktop, once: &[WindowInfo], beklenen: &[String], ad: &str) {
    let bas = Instant::now();
    let once_on_hwnd = on_pencere().map(|w| w.hwnd);
    let mut deneme = 0;
    while bas.elapsed() < SON && deneme < 3 {
        std::thread::sleep(Duration::from_millis(35));
        // On plan penceresi zaten yeni bir hedef pencereye gectiyse ek liste taramasi yapmadan don.
        if let Some(o) = on_pencere() {
            if Some(o.hwnd) != once_on_hwnd && !once.iter().any(|p| p.hwnd == o.hwnd) {
                let tek = [o];
                if acilan_pencere(once, &tek, beklenen, ad, false).is_some() {
                    return;
                }
            }
        }
        let Ok(simdi) = pencereler() else { return };
        let Some(w) = acilan_pencere(once, &simdi, beklenen, ad, bas.elapsed() > YENI) else { continue };
        if on_pencere().is_some_and(|o| o.hwnd == w.hwnd) || d.focus(w).is_ok() {
            return;
        }
        deneme += 1;
        std::thread::sleep(Duration::from_millis(80));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn com_ile<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
        std::thread::spawn(move || {
            let _com = Com::new().unwrap();
            f()
        })
        .join()
        .unwrap()
    }
    /// Hicbir sey acmadan yalniz cozum.
    fn coz_com(ad: &str) -> Result<(String, Vec<String>)> {
        let ad = ad_denetle(ad)?;
        com_ile(move || coz(&ad))
    }

    #[test]
    fn sabit_adlar_cozulur() {
        let (p, e) = coz_com("Not Defteri").unwrap();
        assert!(p.to_lowercase().ends_with(r"\system32\notepad.exe") && e == ["notepad.exe"]);
        assert!(coz_com("dosya gezgini").unwrap().0.to_lowercase().ends_with(r"\explorer.exe"));
        assert_eq!(coz_com("ayarlar").unwrap().0, "ms-settings:");
        assert!(matches!(coz_com("zzqx yok boyle bir sey"), Err(Error::NotFound(_))));
        assert!(matches!(coz_com(r"C:\Windows\notepad.exe"), Err(Error::Blocked(_))));
    }

    #[test]
    fn magaza_listesi_okunur() {
        let v = com_ile(|| {
            let mut v = Vec::new();
            magaza_uygulamalari(&mut v).unwrap();
            v
        });
        assert!(!v.is_empty() && v.iter().all(|k| k.hedef.starts_with(r"shell:AppsFolder\")));
    }

    /// Kurulu yazilima bagli: elle calistirilir, bir sey acmaz.
    #[test]
    #[ignore]
    fn yaygin_uygulamalar_cozulur() {
        for ad in ["tarayıcı", "paint", "terminal", "hesap makinesi", "edge", "ekran alıntısı aracı"] {
            assert!(coz_com(ad).is_ok(), "{ad}");
        }
    }
}
