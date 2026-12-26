//! Windows Kimlik Bilgileri Yoneticisi (Credential Manager) uzerinden parola saklama ve sorma.
//! Parola `Gizli` icinde UTF-16 olarak tutulur; birakilirken sifirlanir. `Debug`/`Display`/`Clone` yoktur.
use std::sync::atomic::{compiler_fence, Ordering};

/// Bellekten dusmeden once sifirlanan parola kapsayicisi.
pub struct Gizli(Vec<u16>);

impl Gizli {
    pub fn yeni(mut units: Vec<u16>) -> Self {
        while units.last() == Some(&0) {
            units.pop();
        }
        Self(units)
    }

    #[cfg(test)]
    pub fn metinden(s: &str) -> Self {
        Self::yeni(s.encode_utf16().collect())
    }

    /// Parolayi gecici olarak `&str` olarak verir; cikista gecici tampon sifirlanir.
    pub fn ile_str<R>(&self, f: impl FnOnce(&str) -> R) -> R {
        let mut s = String::from_utf16_lossy(&self.0);
        let r = f(&s);
        unsafe {
            sifirla_u8(s.as_bytes_mut());
        }
        r
    }
}

impl Drop for Gizli {
    fn drop(&mut self) {
        sifirla_u16(&mut self.0);
    }
}

fn sifirla_u16(v: &mut [u16]) {
    for x in v {
        unsafe { std::ptr::write_volatile(x, 0) };
    }
    compiler_fence(Ordering::SeqCst);
}

unsafe fn sifirla_u8(v: &mut [u8]) {
    for x in v {
        std::ptr::write_volatile(x, 0);
    }
    compiler_fence(Ordering::SeqCst);
}

pub trait ParolaKasasi: Send + Sync {
    fn oku(&self, kimlik: &str) -> Result<Option<Gizli>, String>;
    fn sor_ve_yaz(&self, kimlik: &str, baslik: &str, aciklama: &str) -> Result<Option<Gizli>, String>;
    fn sil(&self, kimlik: &str) -> Result<(), String>;
}

pub struct WinKasa;

#[cfg(windows)]
impl ParolaKasasi for WinKasa {
    fn oku(&self, kimlik: &str) -> Result<Option<Gizli>, String> {
        win::oku(kimlik)
    }
    fn sor_ve_yaz(&self, kimlik: &str, baslik: &str, aciklama: &str) -> Result<Option<Gizli>, String> {
        win::sor_ve_yaz(kimlik, baslik, aciklama)
    }
    fn sil(&self, kimlik: &str) -> Result<(), String> {
        win::sil(kimlik)
    }
}

#[cfg(not(windows))]
impl ParolaKasasi for WinKasa {
    fn oku(&self, _: &str) -> Result<Option<Gizli>, String> {
        Ok(None)
    }
    fn sor_ve_yaz(&self, _: &str, _: &str, _: &str) -> Result<Option<Gizli>, String> {
        Err("Parola kasası yalnız Windows'ta kullanılabilir.".into())
    }
    fn sil(&self, _: &str) -> Result<(), String> {
        Ok(())
    }
}

#[cfg(windows)]
mod win {
    use super::{sifirla_u16, sifirla_u8, Gizli};
    use std::ffi::c_void;
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::Foundation::{ERROR_CANCELLED, ERROR_NOT_FOUND};
    use windows::Win32::Security::Credentials::{
        CredDeleteW, CredFree, CredPackAuthenticationBufferW, CredReadW,
        CredUIPromptForWindowsCredentialsW, CredUnPackAuthenticationBufferW, CredWriteW,
        CREDENTIALW, CREDUIWIN_GENERIC, CREDUI_INFOW, CRED_FLAGS,
        CRED_PACK_GENERIC_CREDENTIALS, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC,
    };
    use windows::Win32::System::Com::CoTaskMemFree;

    fn genis(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub(super) fn oku(kimlik: &str) -> Result<Option<Gizli>, String> {
        let hedef = genis(kimlik);
        let mut ptr: *mut CREDENTIALW = std::ptr::null_mut();
        let r = unsafe { CredReadW(PCWSTR(hedef.as_ptr()), CRED_TYPE_GENERIC, 0, &mut ptr) };
        if let Err(e) = r {
            if e.code() == ERROR_NOT_FOUND.to_hresult() {
                return Ok(None);
            }
            return Err("Parola kasası okunamadı.".into());
        }
        if ptr.is_null() {
            return Ok(None);
        }
        let gizli = unsafe {
            let cred = &*ptr;
            let bytes = if cred.CredentialBlob.is_null() || cred.CredentialBlobSize == 0 {
                &[]
            } else {
                std::slice::from_raw_parts(cred.CredentialBlob, cred.CredentialBlobSize as usize)
            };
            let mut units = Vec::with_capacity(bytes.len() / 2);
            for c in bytes.chunks_exact(2) {
                units.push(u16::from_le_bytes([c[0], c[1]]));
            }
            CredFree(ptr.cast());
            Gizli::yeni(units)
        };
        Ok(Some(gizli))
    }

    /// Olmazsa bos.
    pub(super) fn paketle(kullanici: &str, parola: &str) -> Vec<u8> {
        let (kullanici, mut parola) = (genis(kullanici), genis(parola));
        let (mut b, mut n) = (Vec::<u8>::new(), 0u32);
        let (k, p) = (PCWSTR(kullanici.as_ptr()), PCWSTR(parola.as_ptr()));
        unsafe {
            let _ = CredPackAuthenticationBufferW(CRED_PACK_GENERIC_CREDENTIALS, k, p, None, &mut n);
            if n > 0 && n < 65_536 {
                b.resize(n as usize, 0);
                if CredPackAuthenticationBufferW(CRED_PACK_GENERIC_CREDENTIALS, k, p, Some(b.as_mut_ptr()), &mut n).is_err() {
                    b.clear();
                }
            }
        }
        sifirla_u16(&mut parola);
        b
    }

    /// Paketteki parolayi verir; paketi sifirlar.
    pub(super) fn coz(paket: &mut [u8]) -> Result<Gizli, String> {
        // CREDUI sinirlari: kullanici adi 513, parola 256 karakter ve son sifir.
        let (mut user, mut domain, mut pass) = (vec![0u16; 514], vec![0u16; 514], vec![0u16; 258]);
        let (mut user_len, mut domain_len, mut pass_len) = (user.len() as u32, domain.len() as u32, pass.len() as u32);
        let r = unsafe {
            CredUnPackAuthenticationBufferW(
                CRED_PACK_GENERIC_CREDENTIALS,
                paket.as_ptr().cast(),
                paket.len() as u32,
                PWSTR(user.as_mut_ptr()),
                &mut user_len,
                PWSTR(domain.as_mut_ptr()),
                Some(&mut domain_len),
                PWSTR(pass.as_mut_ptr()),
                &mut pass_len,
            )
        };
        unsafe { sifirla_u8(paket) };
        sifirla_u16(&mut user);
        sifirla_u16(&mut domain);
        if r.is_err() {
            sifirla_u16(&mut pass);
            return Err("Girilen parola çözülemedi.".into());
        }
        Ok(Gizli::yeni(pass))
    }

    pub(super) fn sor_ve_yaz(kimlik: &str, baslik: &str, aciklama: &str) -> Result<Option<Gizli>, String> {
        let baslik_w = genis(baslik);
        let aciklama_w = genis(aciklama);
        // Varsayilan kullanici adini doldurmak icin istege bagli giris tamponu.
        let mut in_buf = paketle("Ajan", "");
        let in_len = in_buf.len() as u32;

        let info = CREDUI_INFOW {
            cbSize: size_of::<CREDUI_INFOW>() as u32,
            hwndParent: Default::default(),
            pszMessageText: PCWSTR(aciklama_w.as_ptr()),
            pszCaptionText: PCWSTR(baslik_w.as_ptr()),
            hbmBanner: Default::default(),
        };
        let mut auth_pkg = 0u32;
        let mut out_buf: *mut c_void = std::ptr::null_mut();
        let mut out_len = 0u32;
        let kod = unsafe {
            CredUIPromptForWindowsCredentialsW(
                Some(&info),
                0,
                &mut auth_pkg,
                (!in_buf.is_empty()).then_some(in_buf.as_ptr().cast()),
                if in_buf.is_empty() { 0 } else { in_len },
                &mut out_buf,
                &mut out_len,
                None,
                CREDUIWIN_GENERIC,
            )
        };
        if !in_buf.is_empty() {
            unsafe { sifirla_u8(&mut in_buf) };
        }
        if kod == ERROR_CANCELLED.0 {
            return Ok(None);
        }
        if kod != 0 {
            return Err("Windows parola penceresi açılamadı.".into());
        }
        if out_buf.is_null() || out_len == 0 {
            return Ok(None);
        }

        // Cikti tamponu sifirlanir ve serbest birakilir.
        let gizli = unsafe {
            let r = coz(std::slice::from_raw_parts_mut(out_buf.cast::<u8>(), out_len as usize));
            CoTaskMemFree(Some(out_buf));
            r?
        };
        if gizli.0.is_empty() {
            return Ok(None);
        }
        yaz(kimlik, &gizli)?;
        Ok(Some(gizli))
    }

    fn yaz(kimlik: &str, gizli: &Gizli) -> Result<(), String> {
        let mut hedef = genis(kimlik);
        let mut kullanici = genis("Ajan");
        let mut blob: Vec<u8> = gizli.0.iter().flat_map(|u| u.to_le_bytes()).collect();
        let cred = CREDENTIALW {
            Flags: CRED_FLAGS(0),
            Type: CRED_TYPE_GENERIC,
            TargetName: PWSTR(hedef.as_mut_ptr()),
            Comment: PWSTR::null(),
            LastWritten: Default::default(),
            CredentialBlobSize: blob.len() as u32,
            CredentialBlob: blob.as_mut_ptr(),
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            AttributeCount: 0,
            Attributes: std::ptr::null_mut(),
            TargetAlias: PWSTR::null(),
            UserName: PWSTR(kullanici.as_mut_ptr()),
        };
        let r = unsafe { CredWriteW(&cred, 0) };
        unsafe { sifirla_u8(&mut blob) };
        r.map_err(|_| "Parola Windows kasasına kaydedilemedi.".into())
    }

    pub(super) fn sil(kimlik: &str) -> Result<(), String> {
        let hedef = genis(kimlik);
        let r = unsafe { CredDeleteW(PCWSTR(hedef.as_ptr()), CRED_TYPE_GENERIC, 0) };
        if let Err(e) = r {
            if e.code() != ERROR_NOT_FOUND.to_hresult() {
                return Err("Parola Windows kasasından silinemedi.".into());
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pencere acmadan: Windows'un paketledigi parola geri cozulur.
    #[cfg(windows)]
    #[test]
    fn paketlenen_parola_cozulur() {
        for p in ["TrŞifre123!".to_string(), "x".repeat(256)] {
            let mut b = win::paketle("Ajan", &p);
            assert!(win::coz(&mut b).unwrap().ile_str(|s| s == p));
        }
    }

    #[test]
    fn gizli_utf16_donusur_ve_sifirlanir() {
        let g = Gizli::metinden("TrŞifre123!");
        let ok = g.ile_str(|s| s == "TrŞifre123!");
        assert!(ok);
        let mut buf = "gizli".encode_utf16().collect::<Vec<u16>>();
        sifirla_u16(&mut buf);
        assert!(buf.iter().all(|&c| c == 0));
    }
}
