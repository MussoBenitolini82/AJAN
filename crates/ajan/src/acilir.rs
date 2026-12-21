//! Bir pencere digerinin menusu, acilir listesi veya iletisim kutusu mu? Surece degil sahiplige
//! bakar: gorev cubugu ile Dosya Gezgini ayni surectedir ama birbirinin acilir penceresi degildir.

#[cfg(windows)]
pub fn acilir_mi(acilir: isize, pencere: isize) -> bool {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetAncestor, GetClassNameW, GetGUIThreadInfo, GetWindow, GetWindowThreadProcessId, GA_ROOT, GUITHREADINFO,
        GW_OWNER,
    };
    let (mut h, hedef) = (HWND(acilir as _), HWND(pencere as _));
    if acilir == pencere {
        return false;
    }
    unsafe {
        for _ in 0..8 {
            match GetWindow(h, GW_OWNER) {
                Ok(s) if s == hedef => return true,
                Ok(s) if !s.is_invalid() => h = s,
                _ => break,
            }
        }
        // Klasik menulerin (#32768) sahibi bos olabilir; is parcacigi menunun kime ait oldugunu bilir.
        let h = HWND(acilir as _);
        let mut ad = [0u16; 16];
        let n = GetClassNameW(h, &mut ad).max(0) as usize;
        if String::from_utf16_lossy(&ad[..n]) != "#32768" {
            return false;
        }
        let is = GetWindowThreadProcessId(h, None);
        let mut g = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
        is != 0
            && is == GetWindowThreadProcessId(hedef, None)
            && GetGUIThreadInfo(is, &mut g).is_ok()
            && !g.hwndMenuOwner.is_invalid()
            && GetAncestor(g.hwndMenuOwner, GA_ROOT) == hedef
    }
}

#[cfg(not(windows))]
pub fn acilir_mi(_acilir: isize, _pencere: isize) -> bool {
    false
}
