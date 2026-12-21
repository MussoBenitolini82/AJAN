//! Windows yerleşik WinHTTP tabanlı saf FFI HTTP/HTTPS istemcisi.
//! Harici crate veya `curl.exe` süreç başlatma maliyeti olmadan TLS/HTTP2 ve bağlantı havuzu sağlar.

use std::time::Duration;

const GET_AZAMI_BAYT: usize = 4 * 1024 * 1024;
const POST_AZAMI_BAYT: usize = 8 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ParsedUrl {
    pub https: bool,
    pub host: String,
    pub port: u16,
    pub path: String,
}

pub(crate) fn parse_url(url: &str) -> Result<ParsedUrl, String> {
    let temiz = url.trim();
    let (https, varsayilan_port, kalan) = if temiz
        .as_bytes()
        .get(..8)
        .is_some_and(|b| b.eq_ignore_ascii_case(b"https://"))
    {
        (true, 443u16, &temiz[8..])
    } else if temiz
        .as_bytes()
        .get(..7)
        .is_some_and(|b| b.eq_ignore_ascii_case(b"http://"))
    {
        (false, 80u16, &temiz[7..])
    } else {
        return Err(format!("Yalnız http:// veya https:// URL desteklenir: {temiz}"));
    };

    // #fragment kısmını at.
    let kalan = kalan.split('#').next().unwrap_or(kalan);
    let (yetki, path) = match kalan.find(['/', '?']) {
        Some(i) if kalan.as_bytes()[i] == b'/' => (&kalan[..i], kalan[i..].to_string()),
        Some(i) => (&kalan[..i], format!("/{}", &kalan[i..])),
        None => (kalan, "/".to_string()),
    };

    if yetki.is_empty() {
        return Err(format!("Geçersiz URL (host boş): {temiz}"));
    }

    let (host, port) = if let Some(ic) = yetki.strip_prefix('[') {
        let kapanis = ic
            .find(']')
            .ok_or_else(|| format!("Geçersiz IPv6 host: {temiz}"))?;
        let h = &ic[..kapanis];
        if h.is_empty() {
            return Err(format!("Geçersiz URL (IPv6 host boş): {temiz}"));
        }
        let sonrasi = &ic[kapanis + 1..];
        if sonrasi.is_empty() {
            (h.to_string(), varsayilan_port)
        } else if let Some(p_str) = sonrasi.strip_prefix(':') {
            let p = p_str
                .parse::<u16>()
                .map_err(|_| format!("Geçersiz port: {p_str}"))?;
            if p == 0 {
                return Err(format!("Geçersiz port: {p_str}"));
            }
            (h.to_string(), p)
        } else {
            return Err(format!("Geçersiz IPv6 yetki bölümü: {yetki}"));
        }
    } else if let Some((h, p_str)) = yetki.rsplit_once(':') {
        if h.is_empty() || h.contains(':') {
            return Err(format!("Geçersiz host/port: {yetki}"));
        }
        let p = p_str
            .parse::<u16>()
            .map_err(|_| format!("Geçersiz port: {p_str}"))?;
        if p == 0 {
            return Err(format!("Geçersiz port: {p_str}"));
        }
        (h.to_string(), p)
    } else {
        (yetki.to_string(), varsayilan_port)
    };

    if host
        .bytes()
        .any(|b| b.is_ascii_whitespace() || b.is_ascii_control())
    {
        return Err(format!("Geçersiz host: {host}"));
    }

    Ok(ParsedUrl {
        https,
        host,
        port,
        path,
    })
}

/// Verilen HTTP/HTTPS adresinden metin indirir (yönlendirmeleri izler, en çok 4 MB).
pub fn get_text(url: &str, user_agent: &str, timeout: Duration) -> Result<String, String> {
    let mut basliklar = Vec::new();
    if !user_agent.trim().is_empty() {
        basliklar.push(("User-Agent".to_string(), user_agent.to_string()));
    }
    let bayt = imp::istek_gonder(
        "GET",
        url,
        &basliklar,
        &[],
        timeout,
        true,
        GET_AZAMI_BAYT,
        true,
    )?;
    Ok(String::from_utf8_lossy(&bayt).into_owned())
}

/// Verilen HTTP/HTTPS adresine JSON POST isteği gönderir (en çok 8 MB yanıt).
pub fn post_json(
    url: &str,
    headers: &[(String, String)],
    body: &[u8],
    timeout: Duration,
) -> Result<Vec<u8>, String> {
    let mut basliklar = headers.to_vec();
    let ct_var = headers
        .iter()
        .any(|(k, _)| k.trim().eq_ignore_ascii_case("content-type"));
    if !ct_var {
        basliklar.push(("Content-Type".to_string(), "application/json".to_string()));
    }
    imp::istek_gonder(
        "POST",
        url,
        &basliklar,
        body,
        timeout,
        false,
        POST_AZAMI_BAYT,
        false,
    )
}

#[cfg(windows)]
#[allow(non_camel_case_types, clippy::upper_case_acronyms)]
mod imp {
    use super::parse_url;
    use std::ptr;
    use std::sync::OnceLock;
    use std::time::Duration;

    type HINTERNET = *mut core::ffi::c_void;
    type LPCWSTR = *const u16;
    type BOOL = i32;
    type DWORD = u32;
    type INTERNET_PORT = u16;
    type DWORD_PTR = usize;

    const WINHTTP_ACCESS_TYPE_DEFAULT_PROXY: DWORD = 0;
    const WINHTTP_FLAG_SECURE: DWORD = 0x0080_0000;
    const WINHTTP_ADDREQ_FLAG_ADD: DWORD = 0x2000_0000;
    const WINHTTP_ADDREQ_FLAG_REPLACE: DWORD = 0x8000_0000;
    const WINHTTP_QUERY_STATUS_CODE: DWORD = 19;
    const WINHTTP_QUERY_FLAG_NUMBER: DWORD = 0x2000_0000;
    const WINHTTP_OPTION_REDIRECT_POLICY: DWORD = 88;
    const WINHTTP_OPTION_REDIRECT_POLICY_ALWAYS: DWORD = 2;

    #[link(name = "winhttp")]
    extern "system" {
        fn WinHttpOpen(
            agent: LPCWSTR,
            access_type: DWORD,
            proxy: LPCWSTR,
            bypass: LPCWSTR,
            flags: DWORD,
        ) -> HINTERNET;
        fn WinHttpCloseHandle(h: HINTERNET) -> BOOL;
        fn WinHttpSetTimeouts(
            h: HINTERNET,
            resolve: i32,
            connect: i32,
            send: i32,
            receive: i32,
        ) -> BOOL;
        fn WinHttpSetOption(
            h: HINTERNET,
            option: DWORD,
            buf: *const core::ffi::c_void,
            len: DWORD,
        ) -> BOOL;
        fn WinHttpConnect(
            session: HINTERNET,
            server: LPCWSTR,
            port: INTERNET_PORT,
            reserved: DWORD,
        ) -> HINTERNET;
        fn WinHttpOpenRequest(
            conn: HINTERNET,
            verb: LPCWSTR,
            object_name: LPCWSTR,
            version: LPCWSTR,
            referrer: LPCWSTR,
            accept_types: *const LPCWSTR,
            flags: DWORD,
        ) -> HINTERNET;
        fn WinHttpAddRequestHeaders(
            req: HINTERNET,
            headers: LPCWSTR,
            headers_len: DWORD,
            modifiers: DWORD,
        ) -> BOOL;
        fn WinHttpSendRequest(
            req: HINTERNET,
            headers: LPCWSTR,
            headers_len: DWORD,
            optional: *const core::ffi::c_void,
            optional_len: DWORD,
            total_len: DWORD,
            context: DWORD_PTR,
        ) -> BOOL;
        fn WinHttpReceiveResponse(req: HINTERNET, reserved: *mut core::ffi::c_void) -> BOOL;
        fn WinHttpQueryHeaders(
            req: HINTERNET,
            info_level: DWORD,
            name: LPCWSTR,
            buf: *mut core::ffi::c_void,
            buf_len: *mut DWORD,
            index: *mut DWORD,
        ) -> BOOL;
        fn WinHttpQueryDataAvailable(req: HINTERNET, avail: *mut DWORD) -> BOOL;
        fn WinHttpReadData(
            req: HINTERNET,
            buf: *mut core::ffi::c_void,
            to_read: DWORD,
            read: *mut DWORD,
        ) -> BOOL;
    }

    struct Handle(HINTERNET);

    impl Drop for Handle {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    WinHttpCloseHandle(self.0);
                }
            }
        }
    }

    static OTURUM: OnceLock<usize> = OnceLock::new();

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(core::iter::once(0)).collect()
    }

    fn son_hata() -> String {
        let e = std::io::Error::last_os_error();
        match e.raw_os_error() {
            Some(kod) => format!("WinHTTP hata {kod} ({e})"),
            None => e.to_string(),
        }
    }

    fn oturum_al() -> Result<HINTERNET, String> {
        if let Some(&h) = OTURUM.get() {
            return Ok(h as HINTERNET);
        }
        let ajan_w = wide("Ajan/1.0");
        let raw = unsafe {
            WinHttpOpen(
                ajan_w.as_ptr(),
                WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
                ptr::null(),
                ptr::null(),
                0,
            )
        };
        if raw.is_null() {
            return Err(format!("WinHttpOpen başarısız: {}", son_hata()));
        }
        match OTURUM.set(raw as usize) {
            Ok(()) => Ok(raw),
            Err(_) => {
                unsafe {
                    WinHttpCloseHandle(raw);
                }
                Ok(*OTURUM.get().unwrap() as HINTERNET)
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn istek_gonder(
        metot: &str,
        url: &str,
        basliklar: &[(String, String)],
        govde: &[u8],
        timeout: Duration,
        yonlendir: bool,
        max_bytes: usize,
        sinirda_kes: bool,
    ) -> Result<Vec<u8>, String> {
        let hedef = parse_url(url)?;
        let session = oturum_al()?;

        let host_w = wide(&hedef.host);
        let conn_raw = unsafe { WinHttpConnect(session, host_w.as_ptr(), hedef.port, 0) };
        if conn_raw.is_null() {
            return Err(format!(
                "WinHttpConnect başarısız ({}:{}): {}",
                hedef.host,
                hedef.port,
                son_hata()
            ));
        }
        let conn = Handle(conn_raw);

        let metot_w = wide(metot);
        let yol_w = wide(&hedef.path);
        let flags: DWORD = if hedef.https { WINHTTP_FLAG_SECURE } else { 0 };
        let req_raw = unsafe {
            WinHttpOpenRequest(
                conn.0,
                metot_w.as_ptr(),
                yol_w.as_ptr(),
                ptr::null(),
                ptr::null(),
                ptr::null(),
                flags,
            )
        };
        if req_raw.is_null() {
            return Err(format!("WinHttpOpenRequest başarısız: {}", son_hata()));
        }
        let req = Handle(req_raw);

        let ms = i32::try_from(timeout.as_millis().min(i32::MAX as u128))
            .unwrap_or(i32::MAX)
            .max(1);
        let baglan_ms = ms.min(15_000);
        let _ = unsafe { WinHttpSetTimeouts(req.0, baglan_ms, baglan_ms, ms, ms) };

        if yonlendir {
            let politika: DWORD = WINHTTP_OPTION_REDIRECT_POLICY_ALWAYS;
            let _ = unsafe {
                WinHttpSetOption(
                    req.0,
                    WINHTTP_OPTION_REDIRECT_POLICY,
                    (&politika as *const DWORD).cast(),
                    core::mem::size_of::<DWORD>() as DWORD,
                )
            };
        }

        for (k, v) in basliklar {
            let k = k.trim();
            let v = v.trim();
            if k.is_empty() {
                continue;
            }
            let satir_w = wide(&format!("{k}: {v}"));
            let uzunluk = u32::try_from(satir_w.len().saturating_sub(1))
                .map_err(|_| "HTTP başlığı çok uzun".to_string())?;
            let ok = unsafe {
                WinHttpAddRequestHeaders(
                    req.0,
                    satir_w.as_ptr(),
                    uzunluk,
                    WINHTTP_ADDREQ_FLAG_ADD | WINHTTP_ADDREQ_FLAG_REPLACE,
                )
            };
            if ok == 0 {
                return Err(format!("HTTP başlığı eklenemedi ({k}): {}", son_hata()));
            }
        }

        let body_len =
            u32::try_from(govde.len()).map_err(|_| "İstek gövdesi çok büyük".to_string())?;
        let optional_ptr = if govde.is_empty() {
            ptr::null()
        } else {
            govde.as_ptr().cast()
        };
        let ok = unsafe {
            WinHttpSendRequest(
                req.0,
                ptr::null(),
                0,
                optional_ptr,
                body_len,
                body_len,
                0,
            )
        };
        if ok == 0 {
            return Err(format!("API bağlantı hatası: {}", son_hata()));
        }

        let ok = unsafe { WinHttpReceiveResponse(req.0, ptr::null_mut()) };
        if ok == 0 {
            return Err(format!("API yanıtı alınamadı: {}", son_hata()));
        }

        let mut status: DWORD = 0;
        let mut status_len: DWORD = core::mem::size_of::<DWORD>() as DWORD;
        let ok = unsafe {
            WinHttpQueryHeaders(
                req.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                ptr::null(),
                (&mut status as *mut DWORD).cast(),
                &mut status_len,
                ptr::null_mut(),
            )
        };
        if ok == 0 {
            return Err(format!("HTTP durum kodu okunamadı: {}", son_hata()));
        }

        let mut out = Vec::new();
        'oku: loop {
            let mut avail: DWORD = 0;
            let ok = unsafe { WinHttpQueryDataAvailable(req.0, &mut avail) };
            if ok == 0 {
                return Err(format!("HTTP yanıt verisi sorgulanamadı: {}", son_hata()));
            }
            if avail == 0 {
                break;
            }
            let mut kalan_parca = avail as usize;
            while kalan_parca > 0 {
                if out.len() >= max_bytes {
                    if sinirda_kes {
                        break 'oku;
                    }
                    return Err(format!("HTTP yanıtı boyut sınırını aştı ({max_bytes} bayt)"));
                }
                let kalan_sinir = max_bytes - out.len();
                let oku_istek = kalan_parca.min(kalan_sinir).min(64 * 1024);
                let eski_uzunluk = out.len();
                out.resize(eski_uzunluk + oku_istek, 0);
                let mut okunan: DWORD = 0;
                let ok = unsafe {
                    WinHttpReadData(
                        req.0,
                        out[eski_uzunluk..].as_mut_ptr().cast(),
                        oku_istek as DWORD,
                        &mut okunan,
                    )
                };
                if ok == 0 {
                    return Err(format!("HTTP yanıtı okunamadı: {}", son_hata()));
                }
                out.truncate(eski_uzunluk + okunan as usize);
                if okunan == 0 {
                    break 'oku;
                }
                kalan_parca = kalan_parca.saturating_sub(okunan as usize);
            }
        }

        if !(200..300).contains(&status) {
            let ozet = String::from_utf8_lossy(&out);
            let kisa: String = ozet.trim().chars().take(240).collect();
            return Err(if kisa.is_empty() {
                format!("HTTP {status}")
            } else {
                format!("HTTP {status}: {kisa}")
            });
        }

        Ok(out)
    }
}

#[cfg(not(windows))]
mod imp {
    use super::parse_url;
    use std::time::Duration;

    #[allow(clippy::too_many_arguments)]
    pub(super) fn istek_gonder(
        _metot: &str,
        url: &str,
        _basliklar: &[(String, String)],
        _govde: &[u8],
        _timeout: Duration,
        _yonlendir: bool,
        _max_bytes: usize,
        _sinirda_kes: bool,
    ) -> Result<Vec<u8>, String> {
        let _ = parse_url(url)?;
        Err("WinHTTP istemcisi yalnızca Windows üzerinde desteklenir.".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_ayristirma_http_ve_https() {
        let p = parse_url("https://api.openai.com/v1/chat/completions").unwrap();
        assert_eq!(
            p,
            ParsedUrl {
                https: true,
                host: "api.openai.com".into(),
                port: 443,
                path: "/v1/chat/completions".into(),
            }
        );

        let p = parse_url("http://example.com").unwrap();
        assert_eq!(
            p,
            ParsedUrl {
                https: false,
                host: "example.com".into(),
                port: 80,
                path: "/".into(),
            }
        );

        let p = parse_url("https://example.com:8443/yol?a=1&b=2#bolum").unwrap();
        assert_eq!(
            p,
            ParsedUrl {
                https: true,
                host: "example.com".into(),
                port: 8443,
                path: "/yol?a=1&b=2".into(),
            }
        );

        let p = parse_url("http://127.0.0.1:11434/api/chat?stream=false#son").unwrap();
        assert_eq!(
            p,
            ParsedUrl {
                https: false,
                host: "127.0.0.1".into(),
                port: 11434,
                path: "/api/chat?stream=false".into(),
            }
        );

        let p = parse_url("http://[::1]:8080/test?x=1#frag").unwrap();
        assert_eq!(
            p,
            ParsedUrl {
                https: false,
                host: "::1".into(),
                port: 8080,
                path: "/test?x=1".into(),
            }
        );

        let p = parse_url("https://[::1]/sadece").unwrap();
        assert_eq!(
            p,
            ParsedUrl {
                https: true,
                host: "::1".into(),
                port: 443,
                path: "/sadece".into(),
            }
        );

        let p = parse_url("https://example.com?q=rust#top").unwrap();
        assert_eq!(
            p,
            ParsedUrl {
                https: true,
                host: "example.com".into(),
                port: 443,
                path: "/?q=rust".into(),
            }
        );

        assert!(parse_url("ftp://example.com/dosya").is_err());
        assert!(parse_url("example.com/semasiz").is_err());
        assert!(parse_url("https:///bos-host").is_err());
        assert!(parse_url("http://example.com:99999/gecersiz-port").is_err());
        assert!(parse_url("http://[::1/eksik-parantez").is_err());
    }
}
