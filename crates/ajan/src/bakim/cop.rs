//! Geri Donusum Kutusu'na tasima. Windows sigmayan ya da kutusu kapali surucudeki dosyayi sessizce
//! kalici silebilir; bu yuzden once kutunun yeri olculur, sonra her oge icin "geri donusum" sozu aranir.
#![cfg(windows)]
use std::cell::Cell;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::SeqCst};
use std::sync::Arc;
use windows::core::{IUnknown, IUnknown_Vtbl, Interface, GUID, HRESULT, HSTRING, PCWSTR};
use windows::Win32::Foundation::{ERROR_SUCCESS, E_ABORT, E_NOINTERFACE};
use windows::Win32::Storage::FileSystem::GetVolumeNameForVolumeMountPointW;
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL, COINIT_APARTMENTTHREADED};
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
use windows::Win32::UI::Shell::{
    FileOperation, IFileOperation, IFileOperationProgressSink, IFileOperationProgressSink_Vtbl, IShellItem, SHCreateItemFromParsingName, SHQueryRecycleBinW,
    SIGDN_FILESYSPATH,
    FILEOPERATION_FLAGS, FOFX_RECYCLEONDELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, SHQUERYRBINFO,
};

/// `TSF_DELETE_RECYCLE_IF_POSSIBLE`
const GERI_DONUSUM: u32 = 0x80;

/// Kutudaki dosyalarin boyu.
pub fn kutu_boyu(surucu: &str) -> Option<u64> {
    // Kabuk burada COM kullanir. Acilmazsa baska is parcaciginin actigina yaslanir ve o kapaninca surec coker.
    let _com = crate::kisayol::Com::baslat(COINIT_APARTMENTTHREADED).ok()?;
    let mut b = SHQUERYRBINFO { cbSize: size_of::<SHQUERYRBINFO>() as u32, ..Default::default() };
    unsafe { SHQueryRecycleBinW(&HSTRING::from(format!("{surucu}\\")), &mut b) }.ok()?;
    Some(b.i64Size.max(0) as u64)
}

/// Kutuya, icindekiler silinmeden daha ne kadar sigar? Kutu kapaliysa hata.
pub fn bos_yer(surucu: &str, surucu_boyu: u64) -> Result<u64, String> {
    let mut ad = [0u16; 64];
    unsafe { GetVolumeNameForVolumeMountPointW(&HSTRING::from(format!("{surucu}\\")), &mut ad) }.map_err(|e| format!("Sürücü okunamadı: {}", e.message()))?;
    let ad = String::from_utf16_lossy(&ad);
    let guid = ad.split_once('{').and_then(|(_, k)| k.split_once('}')).map(|(g, _)| g).ok_or("Sürücü kimliği okunamadı.")?;
    let yol = HSTRING::from(format!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\BitBucket\Volume\{{{guid}}}"));
    let oku = |d: &str| {
        let (mut v, mut n) = (0u32, 4u32);
        (unsafe { RegGetValueW(HKEY_CURRENT_USER, &yol, &HSTRING::from(d), RRF_RT_REG_DWORD, None, Some((&raw mut v).cast()), Some(&mut n)) } == ERROR_SUCCESS).then_some(v)
    };
    if oku("NukeOnDelete") == Some(1) {
        return Err(format!("{surucu} için Geri Dönüşüm Kutusu kapalı; dosyalar kalıcı silineceği için temizlemedim."));
    }
    // Ayar yazilmamissa Windows'un payindan (buyuk diskte yaklasik %5) kucuk bir sinir.
    let sinir = oku("MaxCapacity").map_or(surucu_boyu / 25, |mb| u64::from(mb) << 20);
    let dolu = kutu_boyu(surucu).ok_or("Geri Dönüşüm Kutusu okunamadı; temizlemedim.")?;
    Ok(sinir.saturating_sub(dolu))
}

#[derive(Default)]
struct Sayac {
    kalici: Cell<bool>,
    /// Test, kutuya koydugu dosyayi geri bulabilsin.
    yeni: std::cell::RefCell<Vec<PathBuf>>,
}

/// Elle yazilmis COM nesnesi: `implement` makrosu ek paket istiyor. Basvuru sayaci sifirlaninca silinir.
#[repr(C)]
struct Izleyen {
    tablo: *const IFileOperationProgressSink_Vtbl,
    basvuru: AtomicU32,
    s: Rc<Sayac>,
    dur: Arc<AtomicBool>,
}

type Bu = *mut c_void;
const TAMAM: HRESULT = HRESULT(0);

unsafe extern "system" fn sorgula(bu: Bu, iid: *const GUID, o: *mut Bu) -> HRESULT {
    if *iid == IUnknown::IID || *iid == IFileOperationProgressSink::IID {
        ekle(bu);
        *o = bu;
        return TAMAM;
    }
    *o = std::ptr::null_mut();
    E_NOINTERFACE
}
unsafe extern "system" fn ekle(bu: Bu) -> u32 {
    (*bu.cast::<Izleyen>()).basvuru.fetch_add(1, SeqCst) + 1
}
unsafe extern "system" fn birak(bu: Bu) -> u32 {
    let n = (*bu.cast::<Izleyen>()).basvuru.fetch_sub(1, SeqCst) - 1;
    if n == 0 {
        drop(Box::from_raw(bu.cast::<Izleyen>()));
    }
    n
}
unsafe extern "system" fn silmeden(bu: Bu, bayrak: u32, _: Bu) -> HRESULT {
    let i = &*bu.cast::<Izleyen>();
    if bayrak & GERI_DONUSUM != 0 && !i.s.kalici.get() && !i.dur.load(SeqCst) { TAMAM } else { E_ABORT }
}
unsafe extern "system" fn silince(bu: Bu, _: u32, _: Bu, hr: HRESULT, yeni: Bu) -> HRESULT {
    let i = &*bu.cast::<Izleyen>();
    match IShellItem::from_raw_borrowed(&yeni) {
        Some(y) => {
            if let Ok(a) = y.GetDisplayName(SIGDN_FILESYSPATH) {
                if let Ok(m) = a.to_string() {
                    i.s.yeni.borrow_mut().push(m.into());
                }
                CoTaskMemFree(Some(a.0 as *const _));
            }
        }
        None if hr.is_ok() => i.s.kalici.set(true),
        None => {}
    }
    TAMAM
}
unsafe extern "system" fn bos(_: Bu) -> HRESULT { TAMAM }
unsafe extern "system" fn bitti(_: Bu, _: HRESULT) -> HRESULT { TAMAM }
unsafe extern "system" fn adlandir(_: Bu, _: u32, _: Bu, _: PCWSTR) -> HRESULT { TAMAM }
unsafe extern "system" fn adlandirdi(_: Bu, _: u32, _: Bu, _: PCWSTR, _: HRESULT, _: Bu) -> HRESULT { TAMAM }
unsafe extern "system" fn tasiyor(_: Bu, _: u32, _: Bu, _: Bu, _: PCWSTR) -> HRESULT { TAMAM }
unsafe extern "system" fn tasidi(_: Bu, _: u32, _: Bu, _: Bu, _: PCWSTR, _: HRESULT, _: Bu) -> HRESULT { TAMAM }
unsafe extern "system" fn yaratti(_: Bu, _: u32, _: Bu, _: PCWSTR, _: PCWSTR, _: u32, _: HRESULT, _: Bu) -> HRESULT { TAMAM }
unsafe extern "system" fn ilerledi(_: Bu, _: u32, _: u32) -> HRESULT { TAMAM }

static TABLO: IFileOperationProgressSink_Vtbl = IFileOperationProgressSink_Vtbl {
    base__: IUnknown_Vtbl { QueryInterface: sorgula, AddRef: ekle, Release: birak },
    StartOperations: bos,
    FinishOperations: bitti,
    PreRenameItem: adlandir,
    PostRenameItem: adlandirdi,
    PreMoveItem: tasiyor,
    PostMoveItem: tasidi,
    PreCopyItem: tasiyor,
    PostCopyItem: tasidi,
    PreDeleteItem: silmeden,
    PostDeleteItem: silince,
    PreNewItem: adlandir,
    PostNewItem: yaratti,
    UpdateProgress: ilerledi,
    ResetTimer: bos,
    PauseTimer: bos,
    ResumeTimer: bos,
};

fn izleyen(s: Rc<Sayac>, dur: Arc<AtomicBool>) -> IFileOperationProgressSink {
    let i = Box::new(Izleyen { tablo: &TABLO, basvuru: AtomicU32::new(1), s, dur });
    unsafe { IFileOperationProgressSink::from_raw(Box::into_raw(i).cast()) }
}

fn tasi_ic(yollar: &[PathBuf], dur: Arc<AtomicBool>) -> Result<Vec<PathBuf>, String> {
    let h = |e: windows::core::Error| format!("Geri Dönüşüm Kutusu'na taşınamadı: {}", crate::kisayol::hata(&e));
    let _com = crate::kisayol::Com::baslat(COINIT_APARTMENTTHREADED)?;
    let s = Rc::new(Sayac::default());
    unsafe {
        let is: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL).map_err(h)?;
        is.SetOperationFlags(FILEOPERATION_FLAGS(FOF_ALLOWUNDO.0 | FOF_NOCONFIRMATION.0 | FOF_SILENT.0 | FOF_NOERRORUI.0) | FOFX_RECYCLEONDELETE).map_err(h)?;
        let izleyen = izleyen(s.clone(), dur);
        for y in yollar {
            // Bu arada kaybolan oge otekileri durdurmasin.
            if let Ok(o) = SHCreateItemFromParsingName::<_, _, IShellItem>(&crate::kisayol::genis(Path::new(&y)), None) {
                is.DeleteItem(&o, &izleyen).map_err(h)?;
            }
        }
        let r = is.PerformOperations();
        if s.kalici.get() {
            return Err("Windows bir ögeyi Geri Dönüşüm Kutusu'na koymadan sildi; temizlemeyi durdurdum.".into());
        }
        // Atlanan oge de hata sayilir; ne tasindigini cagiran dosyalara bakarak sayar.
        if s.yeni.borrow().is_empty() {
            r.map_err(h)?;
        }
    }
    let yeni = s.yeni.borrow().clone();
    Ok(yeni)
}

/// Tek bir dosyayı (sabit sürücü + kutu açık + sığıyor şartıyla) Geri Dönüşüm Kutusu'na atar.
/// Hata dönüşü `(ileti, gecici_mi)` şeklindedir.
pub fn dosya_at(yol: &Path) -> Result<(), (String, bool)> {
    use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW, GetVolumePathNameW};
    const DRIVE_FIXED: u32 = 3;
    let genis = crate::kisayol::genis(yol);
    let mut kok = [0u16; 1024];
    let kok_ok = unsafe { GetVolumePathNameW(&genis, &mut kok) }.is_ok();
    let sabit = kok_ok && unsafe { GetDriveTypeW(PCWSTR(kok.as_ptr())) } == DRIVE_FIXED;
    if !sabit {
        return Err(("bu sürücüde Geri Dönüşüm Kutusu yok; dosyayı kendin sil".into(), false));
    }
    let uzunluk = kok.iter().position(|&c| c == 0).unwrap_or(kok.len());
    let surucu = String::from_utf16_lossy(&kok[..uzunluk]).trim_end_matches('\\').to_string();
    let mut toplam = 0u64;
    let ok = unsafe { GetDiskFreeSpaceExW(PCWSTR(kok.as_ptr()), None, Some(&mut toplam), None) }.is_ok();
    if !ok || toplam == 0 {
        return Err(("sürücü boyutu okunamadı; dosyayı kendin sil".into(), true));
    }
    let bos = bos_yer(&surucu, toplam).map_err(|e| (e, false))?;
    let m = std::fs::metadata(yol).map_err(|e| (format!("dosya okunamadı: {e}"), true))?;
    // Klasorun boyu 0 gorunur; sigip sigmadigi bilinemez.
    if !m.is_file() || m.len() > bos {
        return Err(("dosya Geri Dönüşüm Kutusu'na sığmıyor; kalıcı silinmesin diye dokunmadım".into(), false));
    }
    tasi(&[yol.to_path_buf()], &|| false).map_err(|e| (e, true))?;
    if yol.exists() {
        return Err(("Geri Dönüşüm Kutusu'na taşınamadı.".into(), true));
    }
    Ok(())
}

/// Kutudaki yeni yerlerini doner.
pub fn tasi(yollar: &[PathBuf], iptal: &dyn Fn() -> bool) -> Result<Vec<PathBuf>, String> {
    let dur = Arc::new(AtomicBool::new(false));
    std::thread::scope(|s| {
        let is = s.spawn(|| tasi_ic(yollar, dur.clone()));
        while !is.is_finished() {
            if iptal() {
                dur.store(true, SeqCst);
            }
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
        is.join().map_err(|_| "Taşıma yarıda kaldı.".to_string())?
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kutunun_yeri_okunur() {
        let s = crate::bakim::sistem_surucusu();
        println!("dolu {:?}, sigan {:?}", kutu_boyu(&s), bos_yer(&s, 475 << 30));
        assert!(kutu_boyu(&s).is_some());
    }

    /// Gercek kutuya kucuk bir klasor koyar, sonra yalniz onu kutudan geri alip siler.
    #[test]
    #[ignore]
    fn canli_geri_donusum() {
        let k = crate::bakim::tests::Klasor::yeni("cop");
        let d = k.0.join("eski");
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("a.txt"), "deneme").unwrap();
        let yeni = tasi(&[d.clone(), k.0.join("yok")], &|| false).unwrap();
        println!("{yeni:?}");
        assert!(!d.exists());
        assert_eq!(yeni.len(), 1);
        assert_eq!(std::fs::read_to_string(yeni[0].join("a.txt")).unwrap(), "deneme");
        std::fs::rename(&yeni[0], &d).unwrap();
        let bilgi = yeni[0].with_file_name(yeni[0].file_name().unwrap().to_string_lossy().replacen("$R", "$I", 1));
        std::fs::remove_file(bilgi).unwrap();

        std::fs::write(k.0.join("b.txt"), "x").unwrap();
        let _ = tasi(&[k.0.join("b.txt")], &|| true);
    }
}
