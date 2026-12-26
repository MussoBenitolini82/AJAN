//! Yerel servisler (Ollama, Chrome CDP vb.) icin harici bagimliliksiz saf Rust HTTP/1.1 istemcisi.
//! `curl.exe` surec baslatma maliyetini kaldirir; yalniz `std::net::TcpStream` ve `serde_json` kullanir.
//! `http://127.0.0.1:...` ardisik istekleri icin tek yuvali `Connection: keep-alive` soket havuzu tutar.
use serde_json::Value;
use std::io::{ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const AZAMI_BASLIK_BAYT: usize = 64 * 1024;

static HAVUZ: Mutex<Option<(String, TcpStream)>> = Mutex::new(None);

#[derive(Debug, Clone, PartialEq, Eq)]
struct ParcalananUrl {
    host: String,
    port: u16,
    yol: String,
    host_baslik: String,
}

enum IstekHata {
    TekrarDene(String),
    Kesin(String),
}

impl IstekHata {
    fn mesaja_cevir(self) -> String {
        match self {
            IstekHata::TekrarDene(s) | IstekHata::Kesin(s) => s,
        }
    }
}

fn tekrarlanabilir_io(e: &std::io::Error) -> bool {
    matches!(
        e.kind(),
        ErrorKind::UnexpectedEof
            | ErrorKind::BrokenPipe
            | ErrorKind::ConnectionReset
            | ErrorKind::ConnectionAborted
    )
}

fn havuz_uygun_mu(host: &str) -> bool {
    host == "127.0.0.1"
}

fn havuzdan_al(anahtar: &str, timeout: Duration) -> Option<TcpStream> {
    let mut kilit = HAVUZ.lock().unwrap_or_else(|e| e.into_inner());
    if kilit.as_ref().map(|(k, _)| k.as_str()) == Some(anahtar) {
        if let Some((_, stream)) = kilit.take() {
            if stream.set_read_timeout(Some(timeout)).is_ok()
                && stream.set_write_timeout(Some(timeout)).is_ok()
            {
                return Some(stream);
            }
        }
    }
    None
}

fn havuza_koy(anahtar: String, stream: TcpStream) {
    let mut kilit = HAVUZ.lock().unwrap_or_else(|e| e.into_inner());
    *kilit = Some((anahtar, stream));
}

fn url_parcala(url: &str) -> Result<ParcalananUrl, String> {
    let temiz = url.trim();
    let kalan = temiz
        .strip_prefix("http://")
        .ok_or_else(|| format!("yalniz http:// URL desteklenir: {temiz}"))?;
    if temiz.bytes().any(|b| b <= b' ' || b == 0x7f) {
        return Err(format!("gecersiz URL (bosluk ya da denetim karakteri): {temiz:?}"));
    }

    let kalan = kalan.split('#').next().unwrap_or(kalan);
    let (yetki, yol) = match kalan.find(['/', '?']) {
        Some(i) if kalan.as_bytes()[i] == b'/' => (&kalan[..i], kalan[i..].to_string()),
        Some(i) => (&kalan[..i], format!("/{}", &kalan[i..])),
        None => (kalan, "/".to_string()),
    };

    if yetki.is_empty() {
        return Err(format!("gecersiz URL (host bos): {temiz}"));
    }

    let (host, port, port_acik) = if let Some(ic) = yetki.strip_prefix('[') {
        let kapanis = ic
            .find(']')
            .ok_or_else(|| format!("gecersiz IPv6 host: {temiz}"))?;
        let h = &ic[..kapanis];
        let sonrasi = &ic[kapanis + 1..];
        if sonrasi.is_empty() {
            (h.to_string(), 80u16, false)
        } else if let Some(p_str) = sonrasi.strip_prefix(':') {
            let p = p_str
                .parse::<u16>()
                .map_err(|_| format!("gecersiz port: {p_str}"))?;
            (h.to_string(), p, true)
        } else {
            return Err(format!("gecersiz IPv6 yetki bolumu: {yetki}"));
        }
    } else if let Some((h, p_str)) = yetki.rsplit_once(':') {
        if h.is_empty() {
            return Err(format!("gecersiz URL (host bos): {temiz}"));
        }
        let p = p_str
            .parse::<u16>()
            .map_err(|_| format!("gecersiz port: {p_str}"))?;
        (h.to_string(), p, true)
    } else {
        (yetki.to_string(), 80u16, false)
    };

    let host_baslik = if host.contains(':') {
        if port_acik {
            format!("[{host}]:{port}")
        } else {
            format!("[{host}]")
        }
    } else if port_acik {
        format!("{host}:{port}")
    } else {
        host.clone()
    };

    Ok(ParcalananUrl {
        host,
        port,
        yol,
        host_baslik,
    })
}

fn baglan(host: &str, port: u16, timeout: Duration) -> Result<TcpStream, String> {
    let adresler: Vec<SocketAddr> = (host, port)
        .to_socket_addrs()
        .map_err(|e| format!("adres cozulemedi ({host}:{port}): {e}"))?
        .collect();

    if adresler.is_empty() {
        return Err(format!("adres bulunamadi: {host}:{port}"));
    }

    let baslangic = Instant::now();
    let mut son_hata = None;

    for addr in adresler {
        let gecen = baslangic.elapsed();
        if gecen >= timeout {
            break;
        }
        let kalan = timeout.saturating_sub(gecen).max(Duration::from_millis(1));
        match TcpStream::connect_timeout(&addr, kalan) {
            Ok(stream) => {
                let _ = stream.set_nodelay(true);
                stream
                    .set_read_timeout(Some(timeout))
                    .map_err(|e| format!("okuma zaman asimi ayarlanamadi: {e}"))?;
                stream
                    .set_write_timeout(Some(timeout))
                    .map_err(|e| format!("yazma zaman asimi ayarlanamadi: {e}"))?;
                return Ok(stream);
            }
            Err(e) => son_hata = Some(e),
        }
    }

    Err(match son_hata {
        Some(e) => format!("baglanti kurulamadi ({host}:{port}): {e}"),
        None => format!("baglanti zaman asimi ({host}:{port})"),
    })
}

fn baslik_bitis_bul(veri: &[u8]) -> Option<(usize, usize)> {
    let crlf = veri.windows(4).position(|w| w == b"\r\n\r\n").map(|p| (p, p + 4));
    let lf = veri.windows(2).position(|w| w == b"\n\n").map(|p| (p, p + 2));
    crlf.into_iter().chain(lf).min()
}

/// Yanit basladiysa istek islenmistir; hata `Kesin`dir, yoksa POST iki kez calisirdi.
fn tampon_doldur(akis: &mut TcpStream, tampon: &mut Vec<u8>) -> Result<(), IstekHata> {
    let mut gecici = [0u8; 8192];
    loop {
        match akis.read(&mut gecici) {
            Ok(0) => {
                return Err(IstekHata::Kesin(
                    "eksik chunked govde: baglanti erken kapandi (EOF)".to_string(),
                ));
            }
            Ok(n) => {
                tampon.extend_from_slice(&gecici[..n]);
                return Ok(());
            }
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => {
                return Err(IstekHata::Kesin(format!("HTTP yaniti okunamadi: {e}")));
            }
        }
    }
}

fn chunked_govde_oku(
    akis: &mut TcpStream,
    tampon: &mut Vec<u8>,
) -> Result<(Vec<u8>, bool), IstekHata> {
    let mut cikti = Vec::new();
    let mut imlec = 0usize;

    loop {
        let satir_sonu = loop {
            if let Some(pos) = tampon[imlec..].windows(2).position(|w| w == b"\r\n") {
                break pos;
            }
            tampon_doldur(akis, tampon)?;
        };

        let boyut_satiri = std::str::from_utf8(&tampon[imlec..imlec + satir_sonu])
            .map_err(|_| IstekHata::Kesin("gecersiz chunked boyut satiri (UTF-8 degil)".into()))?;
        let hex_kisim = boyut_satiri.split(';').next().unwrap_or("").trim();
        let boyut = usize::from_str_radix(hex_kisim, 16)
            .map_err(|_| IstekHata::Kesin(format!("gecersiz chunk boyutu: '{hex_kisim}'")))?;

        imlec += satir_sonu + 2;

        if boyut == 0 {
            // Son parcadan sonraki olasi trailer basliklarini ve son bos CRLF satirini tuket.
            loop {
                let trailer_sonu = loop {
                    if let Some(pos) = tampon[imlec..].windows(2).position(|w| w == b"\r\n") {
                        break pos;
                    }
                    tampon_doldur(akis, tampon)?;
                };
                imlec += trailer_sonu + 2;
                if trailer_sonu == 0 {
                    break;
                }
            }
            return Ok((cikti, imlec == tampon.len()));
        }

        let gereken = imlec
            .checked_add(boyut)
            .and_then(|v| v.checked_add(2))
            .ok_or_else(|| IstekHata::Kesin("chunk boyutu tasti".into()))?;
        while tampon.len() < gereken {
            tampon_doldur(akis, tampon)?;
        }

        cikti.extend_from_slice(&tampon[imlec..imlec + boyut]);
        imlec += boyut;

        if &tampon[imlec..imlec + 2] != b"\r\n" {
            return Err(IstekHata::Kesin(
                "gecersiz chunked govde: parca sonu CRLF degil".to_string(),
            ));
        }
        imlec += 2;

        if imlec >= 64 * 1024 {
            tampon.drain(..imlec);
            imlec = 0;
        }
    }
}

fn tek_istek_calistir(
    akis: &mut TcpStream,
    istek: &[u8],
) -> Result<(u16, Vec<u8>, bool), IstekHata> {
    if let Err(e) = akis.write_all(istek) {
        return Err(if tekrarlanabilir_io(&e) {
            IstekHata::TekrarDene(format!("HTTP istegi yazilamadi: {e}"))
        } else {
            IstekHata::Kesin(format!("HTTP istegi yazilamadi: {e}"))
        });
    }
    if let Err(e) = akis.flush() {
        return Err(if tekrarlanabilir_io(&e) {
            IstekHata::TekrarDene(format!("HTTP istegi gonderilemedi: {e}"))
        } else {
            IstekHata::Kesin(format!("HTTP istegi gonderilemedi: {e}"))
        });
    }

    let mut tampon = Vec::with_capacity(4096);
    let mut gecici = [0u8; 8192];
    let (baslik_son, govde_bas) = loop {
        if let Some(konum) = baslik_bitis_bul(&tampon) {
            // "100 Continue" gibi ara yanit; asil yanit arkadan gelir.
            let ara = tampon.starts_with(b"HTTP/1.") && tampon.get(8..10) == Some(b" 1");
            if ara {
                tampon.drain(..konum.1);
                continue;
            }
            break konum;
        }
        if tampon.len() >= AZAMI_BASLIK_BAYT {
            return Err(IstekHata::Kesin(
                "gecersiz HTTP yaniti: baslik cok buyuk".to_string(),
            ));
        }
        match akis.read(&mut gecici) {
            Ok(0) => {
                let m = "gecersiz HTTP yaniti: baglanti erken kapandi (EOF)".to_string();
                return Err(if tampon.is_empty() { IstekHata::TekrarDene(m) } else { IstekHata::Kesin(m) });
            }
            Ok(n) => tampon.extend_from_slice(&gecici[..n]),
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) if tampon.is_empty() && tekrarlanabilir_io(&e) => {
                return Err(IstekHata::TekrarDene(format!("HTTP yaniti okunamadi: {e}")));
            }
            Err(e) => {
                return Err(IstekHata::Kesin(format!("HTTP yaniti okunamadi: {e}")));
            }
        }
    };

    let baslik_metin = std::str::from_utf8(&tampon[..baslik_son])
        .map_err(|_| IstekHata::Kesin("gecersiz HTTP basligi (UTF-8 degil)".to_string()))?;

    let mut satirlar = baslik_metin.lines();
    let durum_satiri = satirlar
        .next()
        .ok_or_else(|| IstekHata::Kesin("bos HTTP durum satiri".to_string()))?
        .trim();

    let http_10 = durum_satiri.starts_with("HTTP/1.0");
    let durum_kodu = durum_satiri
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .ok_or_else(|| IstekHata::Kesin(format!("gecersiz HTTP durum satiri: {durum_satiri}")))?;

    let mut chunked = false;
    let mut icerik_uzunlugu: Option<usize> = None;
    let mut baglanti_kapat = false;
    let mut baglanti_keep_alive = false;

    for satir in satirlar {
        let Some((ad, deger)) = satir.split_once(':') else {
            continue;
        };
        let ad_kucuk = ad.trim().to_ascii_lowercase();
        let deger_temiz = deger.trim();
        if ad_kucuk == "transfer-encoding" {
            if deger_temiz
                .split(',')
                .any(|parca| parca.trim().eq_ignore_ascii_case("chunked"))
            {
                chunked = true;
            }
        } else if ad_kucuk == "content-length" {
            let len = deger_temiz
                .parse::<usize>()
                .map_err(|_| IstekHata::Kesin(format!("gecersiz Content-Length: {deger_temiz}")))?;
            icerik_uzunlugu = Some(len);
        } else if ad_kucuk == "connection" {
            for parca in deger_temiz.split(',') {
                let p = parca.trim();
                if p.eq_ignore_ascii_case("close") {
                    baglanti_kapat = true;
                } else if p.eq_ignore_ascii_case("keep-alive") {
                    baglanti_keep_alive = true;
                }
            }
        }
    }

    if http_10 && !baglanti_keep_alive {
        baglanti_kapat = true;
    }

    let mut govde_tampon = tampon[govde_bas..].to_vec();
    let govdesiz = matches!(durum_kodu, 204 | 304);
    let (cozulmus_govde, akis_temiz) = if govdesiz {
        (Vec::new(), govde_tampon.is_empty())
    } else if chunked {
        chunked_govde_oku(akis, &mut govde_tampon)?
    } else if let Some(len) = icerik_uzunlugu {
        while govde_tampon.len() < len {
            let kalan = (len - govde_tampon.len()).min(gecici.len());
            match akis.read(&mut gecici[..kalan]) {
                Ok(0) => {
                    return Err(IstekHata::Kesin(format!(
                        "eksik HTTP govdesi: beklenen {len} bayt, alinan {} bayt",
                        govde_tampon.len()
                    )));
                }
                Ok(n) => govde_tampon.extend_from_slice(&gecici[..n]),
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) => {
                    return Err(IstekHata::Kesin(format!("HTTP govdesi okunamadi: {e}")));
                }
            }
        }
        let temiz = govde_tampon.len() == len;
        govde_tampon.truncate(len);
        (govde_tampon, temiz)
    } else {
        loop {
            match akis.read(&mut gecici) {
                Ok(0) => break,
                Ok(n) => govde_tampon.extend_from_slice(&gecici[..n]),
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) => {
                    return Err(IstekHata::Kesin(format!("HTTP govdesi okunamadi: {e}")));
                }
            }
        }
        (govde_tampon, false)
    };

    let havuz_uygun_yanit = (govdesiz || chunked || icerik_uzunlugu.is_some()) && !baglanti_kapat && akis_temiz;
    Ok((durum_kodu, cozulmus_govde, havuz_uygun_yanit))
}

fn istek_gonder(
    metot: &str,
    url: &str,
    icerik_tipi: Option<&str>,
    govde: Option<&[u8]>,
    timeout: Duration,
) -> Result<Vec<u8>, String> {
    let hedef = url_parcala(url)?;
    let havuz_kullan = havuz_uygun_mu(&hedef.host);
    let anahtar = format!("{}:{}", hedef.host, hedef.port);
    let baglanti_baslik = if havuz_kullan { "keep-alive" } else { "close" };

    let mut istek = Vec::with_capacity(256 + govde.map_or(0, |b| b.len()));
    let _ = write!(
        istek,
        "{metot} {} HTTP/1.1\r\nHost: {}\r\nConnection: {baglanti_baslik}\r\n",
        hedef.yol, hedef.host_baslik
    );
    if let Some(ct) = icerik_tipi {
        let _ = write!(istek, "Content-Type: {ct}\r\nAccept: application/json\r\n");
    } else {
        let _ = write!(istek, "Accept: */*\r\n");
    }
    if let Some(b) = govde {
        let _ = write!(istek, "Content-Length: {}\r\n", b.len());
    }
    istek.extend_from_slice(b"\r\n");
    if let Some(b) = govde {
        istek.extend_from_slice(b);
    }

    let (mut akis, havuzdan_geldi) = if havuz_kullan {
        match havuzdan_al(&anahtar, timeout) {
            Some(s) => (s, true),
            None => (baglan(&hedef.host, hedef.port, timeout)?, false),
        }
    } else {
        (baglan(&hedef.host, hedef.port, timeout)?, false)
    };

    let (durum_kodu, cozulmus_govde, havuz_uygun_yanit) =
        match tek_istek_calistir(&mut akis, &istek) {
            Ok(sonuc) => sonuc,
            Err(IstekHata::TekrarDene(_)) if havuzdan_geldi => {
                // Havuzdaki soket bayatlamis/kapanmis; bir kez temiz baglantiyla yeniden dene.
                drop(akis);
                akis = baglan(&hedef.host, hedef.port, timeout)?;
                tek_istek_calistir(&mut akis, &istek).map_err(IstekHata::mesaja_cevir)?
            }
            Err(hata) => return Err(hata.mesaja_cevir()),
        };

    if havuz_kullan && havuz_uygun_yanit {
        havuza_koy(anahtar, akis);
    }

    if !(200..300).contains(&durum_kodu) {
        let ozet = String::from_utf8_lossy(&cozulmus_govde);
        let kisa: String = ozet.trim().chars().take(240).collect();
        return Err(if kisa.is_empty() {
            format!("HTTP {durum_kodu}")
        } else {
            format!("HTTP {durum_kodu}: {kisa}")
        });
    }

    Ok(cozulmus_govde)
}

/// Yerel HTTP/1.1 GET istegi gonderir ve cozulmus govde baytlarini dondurur.
pub fn get_bytes(url: &str, timeout: Duration) -> Result<Vec<u8>, String> {
    istek_gonder("GET", url, None, None, timeout)
}

/// Yerel HTTP/1.1 POST istegi ile JSON govde gonderir ve JSON yaniti cozer.
pub fn post_json(url: &str, govde: &Value, timeout: Duration) -> Result<Value, String> {
    let bayt = serde_json::to_vec(govde)
        .map_err(|e| format!("JSON govde serilestirilemedi: {e}"))?;
    let yanit = istek_gonder("POST", url, Some("application/json"), Some(&bayt), timeout)?;
    serde_json::from_slice(&yanit)
        .map_err(|e| format!("JSON yanit cozulemedi: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;
    use std::thread;

    static TEST_HAVUZ_KILIT: Mutex<()> = Mutex::new(());

    fn test_kilidi() -> std::sync::MutexGuard<'static, ()> {
        TEST_HAVUZ_KILIT.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn yerel_sunucu_baslat<F>(isleyici: F) -> (String, thread::JoinHandle<()>)
    where
        F: FnOnce(TcpStream) + Send + 'static,
    {
        let dinleyici = TcpListener::bind("127.0.0.1:0").expect("yerel port baglanamadi");
        let addr = dinleyici.local_addr().expect("yerel adres alinamadi");
        let handle = thread::spawn(move || {
            let (stream, _) = dinleyici.accept().expect("baglanti kabul edilemedi");
            isleyici(stream);
        });
        (format!("http://127.0.0.1:{}", addr.port()), handle)
    }

    fn istegi_oku(stream: &mut TcpStream) -> (String, Vec<String>, Vec<u8>) {
        let mut okuyucu = BufReader::new(stream.try_clone().expect("stream klonlanamadi"));
        let mut ilk_satir = String::new();
        okuyucu.read_line(&mut ilk_satir).expect("istek satiri okunamadi");

        let mut basliklar = Vec::new();
        let mut content_length = 0usize;
        loop {
            let mut satir = String::new();
            okuyucu.read_line(&mut satir).expect("baslik satiri okunamadi");
            if satir == "\r\n" || satir == "\n" || satir.is_empty() {
                break;
            }
            if let Some((ad, deger)) = satir.split_once(':') {
                if ad.trim().eq_ignore_ascii_case("content-length") {
                    content_length = deger.trim().parse().unwrap_or(0);
                }
            }
            basliklar.push(satir.trim_end().to_string());
        }

        let mut govde = vec![0u8; content_length];
        if content_length > 0 {
            okuyucu.read_exact(&mut govde).expect("istek govdesi okunamadi");
        }
        (ilk_satir.trim_end().to_string(), basliklar, govde)
    }

    #[test]
    fn get_bytes_content_length_calisir() {
        let _g = test_kilidi();
        let (taban, handle) = yerel_sunucu_baslat(|mut stream| {
            let (ilk, basliklar, _) = istegi_oku(&mut stream);
            assert_eq!(ilk, "GET /json/list HTTP/1.1");
            assert!(basliklar
                .iter()
                .any(|h| h.eq_ignore_ascii_case("connection: keep-alive")));

            let govde = b"[{\"type\":\"page\",\"title\":\"Test\"}]";
            let yanit = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                govde.len()
            );
            stream.write_all(yanit.as_bytes()).unwrap();
            stream.write_all(govde).unwrap();
        });

        let sonuc = get_bytes(&format!("{taban}/json/list"), Duration::from_secs(2))
            .expect("GET basarisiz");
        assert_eq!(sonuc, b"[{\"type\":\"page\",\"title\":\"Test\"}]");
        handle.join().unwrap();
    }

    #[test]
    fn post_json_istek_ve_yanit_calisir() {
        let _g = test_kilidi();
        let (taban, handle) = yerel_sunucu_baslat(|mut stream| {
            let (ilk, basliklar, govde) = istegi_oku(&mut stream);
            assert_eq!(ilk, "POST /api/generate HTTP/1.1");
            assert!(basliklar
                .iter()
                .any(|h| h.eq_ignore_ascii_case("content-type: application/json")));
            let gelen: Value = serde_json::from_slice(&govde).expect("istek JSON degil");
            assert_eq!(gelen["model"], "qwen2.5:7b");
            assert_eq!(gelen["stream"], false);

            let yanit_govde = br#"{"response":"merhaba","done":true}"#;
            let yanit = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                yanit_govde.len()
            );
            stream.write_all(yanit.as_bytes()).unwrap();
            stream.write_all(yanit_govde).unwrap();
        });

        let istek = json!({"model": "qwen2.5:7b", "prompt": "selam", "stream": false});
        let yanit = post_json(&format!("{taban}/api/generate"), &istek, Duration::from_secs(2))
            .expect("POST JSON basarisiz");
        assert_eq!(yanit["response"], "merhaba");
        assert_eq!(yanit["done"], true);
        handle.join().unwrap();
    }

    #[test]
    fn chunked_aktarim_cozulur() {
        let _g = test_kilidi();
        let (taban, handle) = yerel_sunucu_baslat(|mut stream| {
            let (ilk, _, _) = istegi_oku(&mut stream);
            assert_eq!(ilk, "GET /api/tags HTTP/1.1");

            // Birden fazla parca ve uzanti (;ext=1) iceren chunked yanit
            let chunked_yanit = concat!(
                "HTTP/1.1 200 OK\r\n",
                "Content-Type: application/json\r\n",
                "Transfer-Encoding: chunked\r\n",
                "Connection: close\r\n",
                "\r\n",
                "b;ext=1\r\n",
                "{\"models\":[",
                "\r\n",
                "e\r\n",
                "\"qwen2.5:7b\"]}",
                "\r\n",
                "0\r\n",
                "\r\n"
            );
            stream.write_all(chunked_yanit.as_bytes()).unwrap();
        });

        let sonuc = get_bytes(&format!("{taban}/api/tags"), Duration::from_secs(2))
            .expect("chunked GET basarisiz");
        let parsed: Value = serde_json::from_slice(&sonuc).expect("chunked JSON cozulemedi");
        assert_eq!(parsed, json!({"models": ["qwen2.5:7b"]}));
        handle.join().unwrap();
    }

    #[test]
    fn post_json_chunked_yaniti_cozer() {
        let _g = test_kilidi();
        let (taban, handle) = yerel_sunucu_baslat(|mut stream| {
            let _ = istegi_oku(&mut stream);
            let yanit = concat!(
                "HTTP/1.1 200 OK\r\n",
                "Transfer-Encoding: chunked\r\n",
                "\r\n",
                "6\r\n{\"ok\":\r\n",
                "5\r\ntrue}\r\n",
                "0\r\n\r\n"
            );
            stream.write_all(yanit.as_bytes()).unwrap();
        });

        let yanit = post_json(&format!("{taban}/chunk"), &json!({"a": 1}), Duration::from_secs(2))
            .expect("chunked POST basarisiz");
        assert_eq!(yanit, json!({"ok": true}));
        handle.join().unwrap();
    }

    #[test]
    fn http_hata_kodu_doner() {
        let _g = test_kilidi();
        let (taban, handle) = yerel_sunucu_baslat(|mut stream| {
            let _ = istegi_oku(&mut stream);
            let govde = b"model bulunamadi";
            let yanit = format!(
                "HTTP/1.1 404 Not Found\r\nContent-Length: {}\r\n\r\n",
                govde.len()
            );
            stream.write_all(yanit.as_bytes()).unwrap();
            stream.write_all(govde).unwrap();
        });

        let err = get_bytes(&format!("{taban}/yok"), Duration::from_secs(2)).unwrap_err();
        assert!(err.contains("404"));
        assert!(err.contains("model bulunamadi"));
        handle.join().unwrap();
    }

    #[test]
    fn gecersiz_url_reddedilir() {
        assert!(get_bytes("https://127.0.0.1:11434/api/tags", Duration::from_secs(1)).is_err());
        assert!(get_bytes("http://:11434/api/tags", Duration::from_secs(1)).is_err());
    }

    #[test]
    fn bozuk_adres_istek_satirini_bolemez() {
        for u in ["http://127.0.0.1:9/a b", "http://127.0.0.1:9/a\r\nX: 1", "http://127.0.0.1\n:9/"] {
            assert!(get_bytes(u, Duration::from_millis(200)).unwrap_err().contains("gecersiz URL"), "{u:?}");
        }
    }

    #[test]
    fn baslik_sonu_govdede_aranmaz() {
        assert_eq!(baslik_bitis_bul(b"HTTP/1.1 200 OK\n\n{\r\n\r\n}"), Some((15, 17)));
        assert_eq!(baslik_bitis_bul(b"HTTP/1.1 200 OK\r\nA: 1\r\n\r\n\n\n"), Some((21, 25)));
        assert_eq!(baslik_bitis_bul(b"HTTP/1.1 200 OK\r\n"), None);
    }

    #[test]
    fn govdesiz_ve_ara_yanitlar_bekletmez() {
        let _g = test_kilidi();
        let (birak, bekle) = std::sync::mpsc::channel::<()>();
        let (taban, handle) = yerel_sunucu_baslat(move |mut stream| {
            let _ = istegi_oku(&mut stream);
            stream.write_all(b"HTTP/1.1 204 No Content\r\n\r\n").unwrap();
            // Ayni soket: ara yanit asil yanit sanilmaz.
            let _ = istegi_oku(&mut stream);
            stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok").unwrap();
            let _ = bekle.recv();
        });
        let bas = Instant::now();
        assert_eq!(get_bytes(&format!("{taban}/bos"), Duration::from_secs(3)), Ok(vec![]));
        assert!(bas.elapsed() < Duration::from_secs(2));
        assert_eq!(get_bytes(&format!("{taban}/ara"), Duration::from_secs(3)), Ok(b"ok".to_vec()));
        birak.send(()).unwrap();
        handle.join().unwrap();
    }

    #[test]
    fn yaniti_baslayan_istek_yinelenmez() {
        let _g = test_kilidi();
        for yarim in ["HTTP/1.1 200 OK\r\nContent-Length: 50\r\n\r\n{", "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\n{", "HTTP/1.1 20"] {
            let dinleyici = TcpListener::bind("127.0.0.1:0").unwrap();
            let taban = format!("http://127.0.0.1:{}", dinleyici.local_addr().unwrap().port());
            let handle = thread::spawn(move || {
                let (mut s, _) = dinleyici.accept().unwrap();
                let _ = istegi_oku(&mut s);
                s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok").unwrap();
                let _ = istegi_oku(&mut s);
                s.write_all(yarim.as_bytes()).unwrap();
                drop(s);
                dinleyici.set_nonblocking(true).unwrap();
                thread::sleep(Duration::from_millis(300));
                assert!(dinleyici.accept().is_err(), "islenmis istek ikinci kez gitti");
            });
            assert_eq!(get_bytes(&taban, Duration::from_secs(2)), Ok(b"ok".to_vec()));
            assert!(post_json(&taban, &json!({"a": 1}), Duration::from_secs(1)).is_err());
            handle.join().unwrap();
        }
    }

    #[test]
    fn keep_alive_tek_sokette_yeniden_kullanilir() {
        let _g = test_kilidi();
        let dinleyici = TcpListener::bind("127.0.0.1:0").expect("yerel port baglanamadi");
        let addr = dinleyici.local_addr().expect("yerel adres alinamadi");
        let taban = format!("http://127.0.0.1:{}", addr.port());

        // Sunucu yalniz TEK accept() yapar ve ayni TCP soketi uzerinde 2 ardisik istegi yanitlar.
        let handle = thread::spawn(move || {
            let (mut stream, _) = dinleyici.accept().expect("ilk baglanti kabul edilemedi");

            let (ilk1, baslik1, _) = istegi_oku(&mut stream);
            assert_eq!(ilk1, "GET /bir HTTP/1.1");
            assert!(baslik1
                .iter()
                .any(|h| h.eq_ignore_ascii_case("connection: keep-alive")));
            let g1 = b"birinci";
            let y1 = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n",
                g1.len()
            );
            stream.write_all(y1.as_bytes()).unwrap();
            stream.write_all(g1).unwrap();
            stream.flush().unwrap();

            let (ilk2, _, _) = istegi_oku(&mut stream);
            assert_eq!(ilk2, "POST /iki HTTP/1.1");
            let y2 = concat!(
                "HTTP/1.1 200 OK\r\n",
                "Transfer-Encoding: chunked\r\n",
                "Connection: close\r\n",
                "\r\n",
                "a\r\n{\"ik\":222}\r\n",
                "0\r\n\r\n"
            );
            stream.write_all(y2.as_bytes()).unwrap();
            stream.flush().unwrap();
        });

        let r1 = get_bytes(&format!("{taban}/bir"), Duration::from_secs(2))
            .expect("ilk keep-alive GET basarisiz");
        assert_eq!(r1, b"birinci");

        let r2 = post_json(&format!("{taban}/iki"), &json!({"x": 1}), Duration::from_secs(2))
            .expect("ikinci keep-alive POST basarisiz");
        assert_eq!(r2, json!({"ik": 222}));
        handle.join().unwrap();
    }

    #[test]
    fn bayat_havuz_baglantisi_yeniden_baglanir() {
        let _g = test_kilidi();
        let dinleyici = TcpListener::bind("127.0.0.1:0").expect("yerel port baglanamadi");
        let addr = dinleyici.local_addr().expect("yerel adres alinamadi");
        let taban = format!("http://127.0.0.1:{}", addr.port());

        let handle = thread::spawn(move || {
            // 1. baglanti: keep-alive yanit ver ama sonra soketi kapat (bayat havuz senaryosu).
            {
                let (mut s1, _) = dinleyici.accept().expect("ilk baglanti alinamadi");
                let _ = istegi_oku(&mut s1);
                let g1 = b"ilk";
                let y1 = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n",
                    g1.len()
                );
                s1.write_all(y1.as_bytes()).unwrap();
                s1.write_all(g1).unwrap();
                s1.flush().unwrap();
                // s1 burada duserek kapanir.
            }

            // 2. baglanti: istemci EOF/Reset gorup otomatik yeniden baglanmali.
            let (mut s2, _) = dinleyici.accept().expect("ikinci baglanti alinamadi");
            let (ilk2, _, _) = istegi_oku(&mut s2);
            assert_eq!(ilk2, "GET /tekrar HTTP/1.1");
            let g2 = b"yeniden";
            let y2 = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                g2.len()
            );
            s2.write_all(y2.as_bytes()).unwrap();
            s2.write_all(g2).unwrap();
            s2.flush().unwrap();
        });

        let r1 = get_bytes(&format!("{taban}/ilk"), Duration::from_secs(2))
            .expect("ilk istek basarisiz");
        assert_eq!(r1, b"ilk");

        // Sunucunun ilk soketi kapatmasinin istemciye ulasmasi icin kisa bekleme.
        thread::sleep(Duration::from_millis(20));

        let r2 = get_bytes(&format!("{taban}/tekrar"), Duration::from_secs(2))
            .expect("bayat soketten yeniden baglanma basarisiz");
        assert_eq!(r2, b"yeniden");
        handle.join().unwrap();
    }
}
