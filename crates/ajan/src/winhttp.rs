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
    Ok(sayfa_coz(&bayt))
}

/// UTF-8 degilse sayfanin yazdigi kodlama; o da yoksa Turkce Windows kodlamasi (1254).
fn sayfa_coz(bayt: &[u8]) -> String {
    match std::str::from_utf8(bayt) {
        Ok(s) => return s.to_string(),
        // Boyut sinirinda kesilen son harf butun sayfanin kodlamasini degistirmesin.
        Err(e) if e.error_len().is_none() && e.valid_up_to() > 0 && !bayt[..e.valid_up_to()].is_ascii() => {
            return String::from_utf8_lossy(&bayt[..e.valid_up_to()]).into_owned();
        }
        Err(_) => {}
    }
    let bas = String::from_utf8_lossy(&bayt[..bayt.len().min(4096)]).to_ascii_lowercase();
    let ad: String = bas.split_once("charset").map_or(String::new(), |(_, k)| {
        let k = k.trim_start_matches([' ', '=', '"', '\'']);
        k.chars().take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_')).collect()
    });
    let turkce = match ad.as_str() {
        "" | "windows-1254" | "iso-8859-9" | "latin5" | "x-cp1254" => true,
        "windows-1252" | "iso-8859-1" | "latin1" | "us-ascii" => false,
        _ => return String::from_utf8_lossy(bayt).into_owned(),
    };
    const UST: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•',
        '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}', 'ž', 'Ÿ',
    ];
    bayt.iter()
        .map(|&b| match b {
            0x80..=0x9f => UST[usize::from(b - 0x80)],
            0xd0 if turkce => 'Ğ',
            0xdd if turkce => 'İ',
            0xde if turkce => 'Ş',
            0xf0 if turkce => 'ğ',
            0xfd if turkce => 'ı',
            0xfe if turkce => 'ş',
            b => char::from(b),
        })
        .collect()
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
    const WINHTTP_OPTION_REDIRECT_POLICY_NEVER: DWORD = 0;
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
        // WinHTTP satır sonunda yeni başlık açar.
        if let Some((k, _)) = basliklar.iter().find(|(k, v)| [k, v].iter().any(|s| s.trim().contains(['\r', '\n', '\0']))) {
            return Err(format!("HTTP başlığı geçersiz ({})", k.escape_debug()));
        }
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
        // Asagidaki sinirlar adim basinadir; damla damla gelen cevap toplamda da sinirlanir.
        let bitis = std::time::Instant::now() + timeout;
        let _ = unsafe { WinHttpSetTimeouts(req.0, baglan_ms, baglan_ms, ms, ms) };

        // API istegi yonlendirilmez: anahtar basligi baska adrese gitmesin.
        let politika = if yonlendir { WINHTTP_OPTION_REDIRECT_POLICY_ALWAYS } else { WINHTTP_OPTION_REDIRECT_POLICY_NEVER };
        let ok = unsafe {
            WinHttpSetOption(
                req.0,
                WINHTTP_OPTION_REDIRECT_POLICY,
                (&politika as *const DWORD).cast(),
                core::mem::size_of::<DWORD>() as DWORD,
            )
        };
        if ok == 0 && !yonlendir {
            return Err(format!("HTTP yönlendirme ayarı yapılamadı: {}", son_hata()));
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
            if std::time::Instant::now() >= bitis {
                return Err("HTTP yanıtı zamanında tamamlanmadı".into());
            }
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
use curl as imp;

/// Windows disinda sistemin `curl` programi kullanilir. Adres, basliklar (API anahtari) ve govde
/// stdin'den verilir; islem listesinde gorunmez.
#[cfg(any(not(windows), test))]
mod curl {
    use super::parse_url;
    use std::io::{Read, Write};
    use std::process::{Command, Stdio};
    use std::time::Duration;

    /// curl ayar dosyasindaki tirnakli deger.
    fn tirnakla(s: &str) -> String {
        let mut o = String::with_capacity(s.len() + 2);
        o.push('"');
        for c in s.chars() {
            match c {
                '"' => o.push_str("\\\""),
                '\\' => o.push_str("\\\\"),
                '\n' => o.push_str("\\n"),
                '\r' => o.push_str("\\r"),
                '\t' => o.push_str("\\t"),
                c => o.push(c),
            }
        }
        o.push('"');
        o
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
        parse_url(url)?;
        let mut ayar = format!("url = {}\nrequest = {}\n", tirnakla(url.trim()), tirnakla(metot));
        for (k, v) in basliklar {
            let (k, v) = (k.trim(), v.trim());
            if k.is_empty() {
                continue;
            }
            if k.contains(['\r', '\n', '\0']) || v.contains(['\r', '\n', '\0']) {
                return Err(format!("HTTP başlığı geçersiz ({})", k.escape_debug()));
            }
            ayar.push_str(&format!("header = {}\n", tirnakla(&format!("{k}: {v}"))));
        }
        if !govde.is_empty() {
            let g = std::str::from_utf8(govde).map_err(|_| "İstek gövdesi UTF-8 değil".to_string())?;
            ayar.push_str(&format!("data-raw = {}\n", tirnakla(g)));
        }

        let mut cmd = Command::new("curl");
        // -q ilk olmali: kullanicinin .curlrc dosyasi okunmaz.
        cmd.args(["-q", "--silent", "--show-error", "--globoff", "--proto", "=http,https"])
            .args(["--max-time", &timeout.as_secs().max(1).to_string(), "--connect-timeout", "15"])
            .args(["--write-out", "%{stderr}\n%{http_code}", "--config", "-"]);
        if yonlendir {
            cmd.args(["--location", "--max-redirs", "10"]);
        }
        let mut c = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("curl başlatılamadı: {e}"))?;
        let (Some(mut giris), Some(cikis), Some(mut hata)) = (c.stdin.take(), c.stdout.take(), c.stderr.take()) else {
            return Err("curl bağlantısı kurulamadı".into());
        };
        let yazan = std::thread::spawn(move || giris.write_all(ayar.as_bytes()));
        let hata = std::thread::spawn(move || {
            let mut s = String::new();
            let _ = hata.read_to_string(&mut s);
            s
        });
        let mut out = Vec::new();
        let okundu = cikis.take(max_bytes as u64 + 1).read_to_end(&mut out);
        let tasti = out.len() > max_bytes;
        if tasti || okundu.is_err() {
            let _ = c.kill();
        }
        let durum = c.wait().map_err(|e| format!("curl beklenemedi: {e}"))?;
        let _ = yazan.join();
        let hata = hata.join().unwrap_or_default();
        okundu.map_err(|e| format!("HTTP yanıtı okunamadı: {e}"))?;
        if tasti {
            if !sinirda_kes {
                return Err(format!("HTTP yanıtı boyut sınırını aştı ({max_bytes} bayt)"));
            }
            out.truncate(max_bytes);
            return Ok(out);
        }
        let (ileti, kod) = hata.rsplit_once('\n').unwrap_or(("", hata.as_str()));
        if !durum.success() {
            return Err(format!("API bağlantı hatası: {}", ileti.trim()));
        }
        let kod: u16 = kod.trim().parse().map_err(|_| "HTTP durum kodu okunamadı".to_string())?;
        if !(200..300).contains(&kod) {
            let kisa: String = String::from_utf8_lossy(&out).trim().chars().take(240).collect();
            return Err(if kisa.is_empty() { format!("HTTP {kod}") } else { format!("HTTP {kod}: {kisa}") });
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;

    #[test]
    fn turkce_sayfa_kodlamasi_cozulur() {
        assert_eq!(sayfa_coz("ışık".as_bytes()), "ışık");
        assert_eq!(sayfa_coz(b"<meta charset=\"windows-1254\">\xfd\xfe\xfdk \xd0\xdd\xde"), "<meta charset=\"windows-1254\">ışık ĞİŞ");
        assert_eq!(sayfa_coz(b"\xe7al\xfd\xfe"), "çalış");
        let kesik = "ışık ş".as_bytes();
        assert_eq!(sayfa_coz(&kesik[..kesik.len() - 1]), "ışık ");
        assert_eq!(sayfa_coz(b"bal\xe7"), "balç");
        assert_eq!(sayfa_coz(b"<meta content='text/html; charset=iso-8859-1'>\xfe"), "<meta content='text/html; charset=iso-8859-1'>þ");
    }

    /// Tek istegi kabul eder, (basliklar, govde) dondurur.
    fn sunucu(cevap: &'static str) -> (String, std::thread::JoinHandle<(String, Vec<u8>)>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let adres = format!("http://{}/v1/x", l.local_addr().unwrap());
        let is = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut r = BufReader::new(s.try_clone().unwrap());
            let (mut bas, mut uzunluk) = (String::new(), 0usize);
            loop {
                let mut satir = String::new();
                r.read_line(&mut satir).unwrap();
                if satir.trim().is_empty() {
                    break;
                }
                if let Some(n) = satir.to_ascii_lowercase().strip_prefix("content-length:") {
                    uzunluk = n.trim().parse().unwrap();
                }
                bas.push_str(&satir);
            }
            let mut govde = vec![0; uzunluk];
            r.read_exact(&mut govde).unwrap();
            s.write_all(cevap.as_bytes()).unwrap();
            (bas, govde)
        });
        (adres, is)
    }

    type Gonder =
        fn(&str, &str, &[(String, String)], &[u8], Duration, bool, usize, bool) -> Result<Vec<u8>, String>;
    #[cfg(windows)]
    const YOLLAR: [Gonder; 2] = [imp::istek_gonder, curl::istek_gonder];
    #[cfg(not(windows))]
    const YOLLAR: [Gonder; 1] = [imp::istek_gonder];

    #[test]
    fn iki_ag_yolu_da_istegi_aynen_iletir() {
        // Turkce, tirnak, ters bolu, @ ve satir sonu bozulmadan gitmeli; govde buyuk olabilir.
        let govde = serde_json::to_vec(&serde_json::json!({"m": format!("@ş\"\\n\n{}", "x".repeat(300_000))})).unwrap();
        let bas = [("Authorization".to_string(), "Bearer a\"b\\c".to_string())];
        for gonder in YOLLAR {
            let (url, is) = sunucu("HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok");
            let r = gonder("POST", &url, &bas, &govde, Duration::from_secs(10), false, 1000, false).unwrap();
            let (b, g) = is.join().unwrap();
            assert_eq!(r, b"ok");
            assert!(b.starts_with("POST /v1/x") && b.contains("Bearer a\"b\\c"), "{b}");
            assert!(g == govde, "govde degisti");
        }
    }

    #[test]
    fn iki_ag_yolu_da_hata_kodunu_ve_yonlendirmeyi_bildirir() {
        for gonder in YOLLAR {
            let (url, is) = sunucu("HTTP/1.1 401 X\r\nContent-Length: 5\r\nConnection: close\r\n\r\nyasak");
            let e = gonder("POST", &url, &[], b"{}", Duration::from_secs(10), false, 1000, false).unwrap_err();
            is.join().unwrap();
            assert_eq!(e, "HTTP 401: yasak");
            // Izlense baglanti hatasi gelirdi.
            let (url, is) = sunucu(
                "HTTP/1.1 302 X\r\nLocation: http://127.0.0.1:1/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            );
            let e = gonder("POST", &url, &[], b"{}", Duration::from_secs(10), false, 1000, false).unwrap_err();
            is.join().unwrap();
            assert_eq!(e, "HTTP 302");
        }
    }

    #[test]
    fn baslik_enjeksiyonu_iki_yolda_da_reddedilir() {
        for gonder in YOLLAR {
            for v in ["a\r\nX-Ek: 1", "a\0b"] {
                let b = [("X-A".to_string(), v.to_string())];
                let r = gonder("GET", "http://127.0.0.1:9/", &b, b"", Duration::from_secs(1), false, 1024, false);
                assert!(r.unwrap_err().contains("başlığı geçersiz"));
            }
        }
    }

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
