//! DXGI Desktop Duplication ile GPU tabanli hizli ekran yakalama.
//! Herhangi bir hata, HDR formati veya ilk bos karede `None` doner ve cagiran GDI'ye duser.
use ortak::Rect;
use std::sync::{Mutex, OnceLock};
use windows::core::Interface;
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_11_0};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
    D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAPPED_SUBRESOURCE,
    D3D11_MAP_READ, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
};
use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_MODE_ROTATION_IDENTITY, DXGI_MODE_ROTATION_UNSPECIFIED,
    DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, IDXGIFactory1, IDXGIOutput1, IDXGIOutputDuplication,
    DXGI_ERROR_ACCESS_LOST, DXGI_ERROR_INVALID_CALL, DXGI_ERROR_WAIT_TIMEOUT,
    DXGI_OUTDUPL_FRAME_INFO,
};

struct OutputDup {
    rect: Rect,
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    dupl: IDXGIOutputDuplication,
    staging: Option<(ID3D11Texture2D, u32, u32)>,
    last_bgra: Vec<u8>,
    w: u32,
    h: u32,
    has_frame: bool,
    /// Ilk kare beklendi ama gelmedi: durgun ekranda her cagri yeniden beklemesin.
    beklendi: bool,
    /// Son kare alinirken ondeki pencere.
    on: isize,
}

#[derive(Default)]
struct DxgiCache {
    outputs: Vec<OutputDup>,
}

/// Erisim `Mutex` ile sirali; D3D11/DXGI arayuzleri MTA guvenlidir.
struct SendDxgiCache(DxgiCache);
unsafe impl Send for SendDxgiCache {}

static DXGI: OnceLock<Mutex<SendDxgiCache>> = OnceLock::new();

/// `ReleaseFrame`'i erken donus ve hata yollarinda bile garanti eder.
struct FrameGuard<'a>(&'a IDXGIOutputDuplication);
impl Drop for FrameGuard<'_> {
    fn drop(&mut self) {
        unsafe {
            let _ = self.0.ReleaseFrame();
        }
    }
}

pub(crate) fn part_in_monitor(monitor: Rect, part: Rect) -> bool {
    part.w > 0
        && part.h > 0
        && part.x >= 0
        && part.y >= 0
        && i64::from(part.x) + i64::from(part.w) <= i64::from(monitor.w)
        && i64::from(part.y) + i64::from(part.h) <= i64::from(monitor.h)
}

pub(crate) fn rect_contains(outer: Rect, inner: Rect) -> bool {
    !inner.is_empty()
        && inner.x >= outer.x
        && inner.y >= outer.y
        && i64::from(inner.x) + i64::from(inner.w) <= i64::from(outer.x) + i64::from(outer.w)
        && i64::from(inner.y) + i64::from(inner.h) <= i64::from(outer.y) + i64::from(outer.h)
}

pub(crate) fn translate_to_monitor(monitor: Rect, seen: Rect) -> Option<Rect> {
    if !rect_contains(monitor, seen) {
        return None;
    }
    Some(Rect { x: seen.x - monitor.x, y: seen.y - monitor.y, w: seen.w, h: seen.h })
}

fn create_output_dup(monitor: Rect) -> Option<OutputDup> {
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
        let mut adapter_idx = 0u32;
        while let Ok(adapter) = factory.EnumAdapters1(adapter_idx) {
            adapter_idx += 1;
            let mut output_idx = 0u32;
            while let Ok(output) = adapter.EnumOutputs(output_idx) {
                output_idx += 1;
                let Ok(desc) = output.GetDesc() else { continue };
                if !desc.AttachedToDesktop.as_bool() {
                    continue;
                }
                let dc = desc.DesktopCoordinates;
                let r = Rect { x: dc.left, y: dc.top, w: dc.right - dc.left, h: dc.bottom - dc.top };
                if r != monitor {
                    continue;
                }
                if desc.Rotation != DXGI_MODE_ROTATION_IDENTITY
                    && desc.Rotation != DXGI_MODE_ROTATION_UNSPECIFIED
                {
                    return None;
                }
                let output1: IDXGIOutput1 = output.cast().ok()?;
                let mut device = None;
                let mut context = None;
                let levels = [D3D_FEATURE_LEVEL_11_0];
                D3D11CreateDevice(
                    &adapter,
                    D3D_DRIVER_TYPE_UNKNOWN,
                    None,
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    Some(&levels),
                    D3D11_SDK_VERSION,
                    Some(&mut device),
                    None,
                    Some(&mut context),
                )
                .ok()?;
                let device = device?;
                let context = context?;
                let dupl = output1.DuplicateOutput(&device).ok()?;
                return Some(OutputDup {
                    rect: monitor,
                    device,
                    context,
                    dupl,
                    staging: None,
                    last_bgra: Vec::new(),
                    w: 0,
                    h: 0,
                    has_frame: false,
                    beklendi: false,
                    on: 0,
                });
            }
        }
        None
    }
}

/// Verilen monitorun DXGI uzerinden yakalanan son BGRA tamponunu `f(data, stride)` ile isler.
/// Basarisizsa (ilk bos kare, HDR, access lost, rotasyon vb.) `None` doner; cagiran GDI'ye duser.
pub(crate) fn capture_region<F, T>(monitor: Rect, part: Rect, f: F) -> Option<T>
where
    F: FnOnce(&[u8], usize) -> T,
{
    if !part_in_monitor(monitor, part) {
        return None;
    }
    let cache_mutex = DXGI.get_or_init(|| Mutex::new(SendDxgiCache(DxgiCache::default())));
    let mut guard = cache_mutex.lock().ok()?;
    let idx = match guard.0.outputs.iter().position(|o| o.rect == monitor) {
        Some(i) => i,
        None => {
            let dup = create_output_dup(monitor)?;
            guard.0.outputs.push(dup);
            guard.0.outputs.len() - 1
        }
    };

    enum Outcome {
        Ready,
        DropEntry,
        KeepWait,
    }

    let outcome = unsafe {
        let entry = &mut guard.0.outputs[idx];
        let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut resource = None;

        let on = GetForegroundWindow().0 as isize;
        let acquired = if !entry.has_frame && !entry.beklendi {
            entry.beklendi = true;
            let mut res = Err(windows::core::Error::from_hresult(DXGI_ERROR_WAIT_TIMEOUT));
            for _ in 0..2 {
                resource = None;
                res = entry.dupl.AcquireNextFrame(100, &mut info, &mut resource);
                if res.is_ok() {
                    break;
                }
                if res.as_ref().err().is_some_and(|e| e.code() != DXGI_ERROR_WAIT_TIMEOUT) {
                    break;
                }
            }
            res
        } else {
            // Pencere yeni one geldiyse eldeki kare oncekini gosteriyor olabilir: cizilmesine pay ver.
            let pay = if entry.has_frame && entry.on != on { 34 } else { 0 };
            entry.dupl.AcquireNextFrame(pay, &mut info, &mut resource)
        };

        entry.on = on;
        match acquired {
            // Yalniz imlec degisti; ilk karede yuzey henuz bostur (siyah).
            Ok(()) if info.LastPresentTime == 0 => {
                drop(FrameGuard(&entry.dupl));
                if entry.has_frame { Outcome::Ready } else { Outcome::KeepWait }
            }
            Ok(()) => {
                let frame_guard = FrameGuard(&entry.dupl);
                let Some(res) = resource else {
                    drop(frame_guard);
                    return None;
                };
                let Ok(tex) = res.cast::<ID3D11Texture2D>() else {
                    drop(frame_guard);
                    guard.0.outputs.remove(idx);
                    return None;
                };
                let mut desc = D3D11_TEXTURE2D_DESC::default();
                tex.GetDesc(&mut desc);
                if desc.Format != DXGI_FORMAT_B8G8R8A8_UNORM || desc.Width == 0 || desc.Height == 0 {
                    drop(frame_guard);
                    guard.0.outputs.remove(idx);
                    return None;
                }
                let need_staging = match &entry.staging {
                    Some((_, sw, sh)) => *sw != desc.Width || *sh != desc.Height,
                    None => true,
                };
                if need_staging {
                    let sdesc = D3D11_TEXTURE2D_DESC {
                        Width: desc.Width,
                        Height: desc.Height,
                        MipLevels: 1,
                        ArraySize: 1,
                        Format: desc.Format,
                        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                        Usage: D3D11_USAGE_STAGING,
                        BindFlags: 0,
                        CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                        MiscFlags: 0,
                    };
                    let mut stg = None;
                    if entry.device.CreateTexture2D(&sdesc, None, Some(&mut stg)).is_err() {
                        drop(frame_guard);
                        guard.0.outputs.remove(idx);
                        return None;
                    }
                    let Some(stg) = stg else {
                        drop(frame_guard);
                        guard.0.outputs.remove(idx);
                        return None;
                    };
                    entry.staging = Some((stg, desc.Width, desc.Height));
                }
                let Some((stg, _, _)) = &entry.staging else {
                    drop(frame_guard);
                    guard.0.outputs.remove(idx);
                    return None;
                };
                entry.context.CopyResource(stg, &tex);
                // CPU kopyasindan once DXGI karesini hemen serbest birak.
                drop(frame_guard);

                let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
                if entry.context.Map(stg, 0, D3D11_MAP_READ, 0, Some(&mut mapped)).is_err() {
                    guard.0.outputs.remove(idx);
                    return None;
                }
                let row_bytes = desc.Width as usize * 4;
                let total = row_bytes * desc.Height as usize;
                let pitch = mapped.RowPitch as usize;
                if mapped.pData.is_null() || pitch < row_bytes {
                    entry.context.Unmap(stg, 0);
                    guard.0.outputs.remove(idx);
                    return None;
                }
                entry.last_bgra.resize(total, 0);
                let src_base = mapped.pData as *const u8;
                for y in 0..desc.Height as usize {
                    let src = src_base.add(y * pitch);
                    let dst = entry.last_bgra.as_mut_ptr().add(y * row_bytes);
                    std::ptr::copy_nonoverlapping(src, dst, row_bytes);
                }
                entry.context.Unmap(stg, 0);
                entry.w = desc.Width;
                entry.h = desc.Height;
                entry.has_frame = true;
                Outcome::Ready
            }
            Err(e) => {
                let code = e.code();
                if code == DXGI_ERROR_WAIT_TIMEOUT {
                    if entry.has_frame {
                        Outcome::Ready
                    } else {
                        Outcome::KeepWait
                    }
                } else if code == DXGI_ERROR_ACCESS_LOST || code == DXGI_ERROR_INVALID_CALL {
                    Outcome::DropEntry
                } else {
                    Outcome::DropEntry
                }
            }
        }
    };

    match outcome {
        Outcome::Ready => {
            let entry = &guard.0.outputs[idx];
            if entry.w != monitor.w as u32 || entry.h != monitor.h as u32 {
                guard.0.outputs.remove(idx);
                return None;
            }
            Some(f(&entry.last_bgra, entry.w as usize * 4))
        }
        Outcome::DropEntry => {
            guard.0.outputs.remove(idx);
            None
        }
        Outcome::KeepWait => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn koordinat_ceviri_ve_sinir_denetimi() {
        let m = Rect { x: 1920, y: 0, w: 1920, h: 1080 };
        assert!(rect_contains(m, Rect { x: 2000, y: 100, w: 800, h: 600 }));
        assert!(!rect_contains(m, Rect { x: 1900, y: 100, w: 800, h: 600 }));
        assert!(!rect_contains(m, Rect { x: 2000, y: 100, w: 0, h: 600 }));
        assert_eq!(
            translate_to_monitor(m, Rect { x: 2020, y: 50, w: 400, h: 300 }),
            Some(Rect { x: 100, y: 50, w: 400, h: 300 })
        );
        assert_eq!(translate_to_monitor(m, Rect { x: 1800, y: 50, w: 400, h: 300 }), None);
        assert!(part_in_monitor(m, Rect { x: 0, y: 0, w: 1920, h: 1080 }));
        assert!(!part_in_monitor(m, Rect { x: -1, y: 0, w: 100, h: 100 }));
        assert!(!part_in_monitor(m, Rect { x: 1900, y: 0, w: 100, h: 100 }));
    }
}
