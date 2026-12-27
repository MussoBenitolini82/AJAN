//! Gercek zamanli token akisi (Canli Yazi Akisi): Ollama `/api/chat` (`"stream": true`) NDJSON istemcisi.
//! Harici surec (`curl.exe`) baslatmadan saf Rust `TcpStream` uzerinden HTTP/1.1 akisi okur.

use ortak::{GuardState, StopToken};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant};

pub(crate) const AKIS_ARALIK_MS: u64 = 80;
const AKIS_PARCA_ESIGI: usize = 6;
const BAGLANTI_ZAMAN_ASIMI_SN: u64 = 10;
const TOPLAM_ZAMAN_ASIMI_SN: u64 = 120;
const OKUMA_KONTROL_MS: u64 = 200;
/// `done:true` gelmeden kopan cevabin sonuna eklenir.
pub(crate) const YARIM_NOTU: &str = "(cevap yarıda kaldı)";

#[derive(Debug, Clone, PartialEq, Eq)]
struct ParcalananUrl {
    host: String,
    port: u16,
    yol: String,
    host_baslik: String,
}

fn url_parcala(url: &str) -> Result<ParcalananUrl, String> {
    let temiz = url.trim();
    let kalan = temiz
        .strip_prefix("http://")
        .ok_or_else(|| format!("yalnız http:// URL desteklenir: {temiz}"))?;

    let kalan = kalan.split('#').next().unwrap_or(kalan);
    let (yetki, yol) = match kalan.find(['/', '?']) {
        Some(i) if kalan.as_bytes()[i] == b'/' => (&kalan[..i], kalan[i..].to_string()),
        Some(i) => (&kalan[..i], format!("/{}", &kalan[i..])),
        None => (kalan, "/".to_string()),
    };

    if yetki.is_empty() {
        return Err(format!("geçersiz URL (host boş): {temiz}"));
    }

    let (host, port, port_acik) = if let Some(ic) = yetki.strip_prefix('[') {
        let kapanis = ic
            .find(']')
            .ok_or_else(|| format!("geçersiz IPv6 host: {temiz}"))?;
        let h = &ic[..kapanis];
        let sonrasi = &ic[kapanis + 1..];
        if sonrasi.is_empty() {
            (h.to_string(), 80u16, false)
        } else if let Some(p_str) = sonrasi.strip_prefix(':') {
            let p = p_str
                .parse::<u16>()
                .map_err(|_| format!("geçersiz port: {p_str}"))?;
            (h.to_string(), p, true)
        } else {
            return Err(format!("geçersiz IPv6 yetki bölümü: {yetki}"));
        }
    } else if let Some((h, p_str)) = yetki.rsplit_once(':') {
        if h.is_empty() {
            return Err(format!("geçersiz URL (host boş): {temiz}"));
        }
        let p = p_str
            .parse::<u16>()
            .map_err(|_| format!("geçersiz port: {p_str}"))?;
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

/// Tasinabilir sunucuyu yalniz bu makinede ve ayardaki baglanti noktasinda ac.
pub(crate) fn yerel_sunucu_adresi(url: &str) -> Option<SocketAddr> {
    let hedef = url_parcala(url).ok()?;
    let ip = if hedef.host.eq_ignore_ascii_case("localhost") {
        std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)
    } else {
        hedef.host.parse().ok()?
    };
    (ip.is_loopback() && hedef.port != 0).then(|| SocketAddr::new(ip, hedef.port))
}

fn tcp_baglan(host: &str, port: u16, timeout: Duration) -> Result<TcpStream, String> {
    let adresler: Vec<SocketAddr> = (host, port)
        .to_socket_addrs()
        .map_err(|e| format!("API adresi çözülemedi ({host}:{port}): {e}"))?
        .collect();

    if adresler.is_empty() {
        return Err(format!("API adresi bulunamadı: {host}:{port}"));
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
                    .set_read_timeout(Some(Duration::from_millis(OKUMA_KONTROL_MS)))
                    .map_err(|e| format!("okuma zaman aşımı ayarlanamadı: {e}"))?;
                stream
                    .set_write_timeout(Some(timeout))
                    .map_err(|e| format!("yazma zaman aşımı ayarlanamadı: {e}"))?;
                return Ok(stream);
            }
            Err(e) => son_hata = Some(e),
        }
    }

    Err(match son_hata {
        Some(e) => format!("API bağlantı hatası ({host}:{port}): {e}"),
        None => format!("API bağlantı zaman aşımı ({host}:{port})"),
    })
}

/// `StopToken` ve toplam zaman asimini her 200 ms okumada kontrol eden `Read` sarmalayicisi.
struct DurdurulabilirOkuyucu<'a> {
    akis: TcpStream,
    stop: &'a StopToken,
    son_zaman: Instant,
}

impl Read for DurdurulabilirOkuyucu<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        loop {
            if self.stop.state() == GuardState::Stopped {
                return Err(std::io::Error::new(
                    ErrorKind::ConnectionAborted,
                    "Durduruldu.",
                ));
            }
            if Instant::now() >= self.son_zaman {
                return Err(std::io::Error::new(
                    ErrorKind::TimedOut,
                    "API bağlantı zaman aşımı",
                ));
            }
            match self.akis.read(buf) {
                Ok(n) => return Ok(n),
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                    continue;
                }
                Err(e) => return Err(e),
            }
        }
    }
}

/// HTTP/1.1 `Transfer-Encoding: chunked` akisini tamponlamadan canli olarak cozen `Read` sarmalayicisi.
struct ChunkedOkuyucu<R> {
    ic: R,
    kalan: usize,
    bitti: bool,
    sonraki_crlf_bekle: bool,
}

impl<R: BufRead> ChunkedOkuyucu<R> {
    fn yeni(ic: R) -> Self {
        Self {
            ic,
            kalan: 0,
            bitti: false,
            sonraki_crlf_bekle: false,
        }
    }
}

impl<R: BufRead> Read for ChunkedOkuyucu<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.bitti || buf.is_empty() {
            return Ok(0);
        }

        while self.kalan == 0 {
            if self.sonraki_crlf_bekle {
                let mut ayirici = String::new();
                let n = self.ic.read_line(&mut ayirici)?;
                if n == 0 {
                    self.bitti = true;
                    return Ok(0);
                }
                if ayirici != "\r\n" && ayirici != "\n" {
                    return Err(std::io::Error::new(
                        ErrorKind::InvalidData,
                        "geçersiz chunked gövde: parça sonu CRLF değil",
                    ));
                }
                self.sonraki_crlf_bekle = false;
            }

            let mut boyut_satiri = String::new();
            let n = self.ic.read_line(&mut boyut_satiri)?;
            if n == 0 {
                self.bitti = true;
                return Ok(0);
            }
            let hex = boyut_satiri.split(';').next().unwrap_or("").trim();
            let boyut = usize::from_str_radix(hex, 16).map_err(|_| {
                std::io::Error::new(
                    ErrorKind::InvalidData,
                    format!("geçersiz chunk boyutu: '{hex}'"),
                )
            })?;

            if boyut == 0 {
                self.bitti = true;
                loop {
                    let mut trailer = String::new();
                    let tn = self.ic.read_line(&mut trailer)?;
                    if tn == 0 || trailer == "\r\n" || trailer == "\n" {
                        break;
                    }
                }
                return Ok(0);
            }

            self.kalan = boyut;
            self.sonraki_crlf_bekle = true;
        }

        let en_fazla = buf.len().min(self.kalan);
        let okunan = self.ic.read(&mut buf[..en_fazla])?;
        if okunan == 0 {
            return Err(std::io::Error::new(
                ErrorKind::UnexpectedEof,
                "chunked akış erken kesildi",
            ));
        }
        self.kalan -= okunan;
        Ok(okunan)
    }
}

/// `ollama_url` icinden olasi `/v1` son ekini soyarak `{ollama_base}/api/chat` adresini uretir.
fn ollama_chat_url(ollama_url: &str) -> String {
    let kirpilmis = ollama_url.trim().trim_end_matches('/');
    let taban = kirpilmis
        .strip_suffix("/v1")
        .unwrap_or(kirpilmis)
        .trim_end_matches('/');
    format!("{taban}/api/chat")
}

/// Tek bir NDJSON satirini cozer.
/// - `Ok(Some(icerik))`: `message.content` parcasi bulundu.
/// - `Ok(None)`: bos satir, iceriksiz kontrol parcasi veya gecersiz/eksik satir.
/// - `Err(hata)`: Ollama sunucusu `{"error": ...}` dondu.
fn ndjson_satir_ayristir(satir: &str) -> Result<Option<String>, String> {
    let temiz = satir.trim();
    if temiz.is_empty() {
        return Ok(None);
    }
    let Ok(deger) = serde_json::from_str::<Value>(temiz) else {
        return Ok(None);
    };
    if let Some(err) = deger.get("error") {
        let msg = err
            .as_str()
            .or_else(|| err.get("message").and_then(Value::as_str))
            .unwrap_or("Ollama akış hatası");
        return Err(format!("Ollama hatası: {msg}"));
    }
    let icerik = deger
        .get("message")
        .and_then(|m| m.get("content"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    Ok(icerik)
}

/// Model ciktisinin basindaki `<think>...</think>` blogunu (ve akis sirasinda henuz kapanmamis
/// `<think>...` on ekini) temizler.
fn think_temizle(metin: &str) -> &str {
    if let Some((_, arka)) = metin.split_once("</think>") {
        return arka.trim_start();
    }
    let kirpilmis = metin.trim_start();
    if kirpilmis.starts_with("<think>") {
        return "";
    }
    // Akis basinda "<think>" etiketi henuz parca parca geliyorsa (orn. "<thi") ekrana sizdirma.
    if !kirpilmis.is_empty() && "<think>".starts_with(kirpilmis) {
        return "";
    }
    metin
}

/// Sunucu cevabi bitirdigini bildirdi mi.
fn bitis_satiri_mi(satir: &str) -> bool {
    serde_json::from_str::<Value>(satir.trim()).is_ok_and(|v| v["done"] == true)
}

fn akis_satirlari_isle<R: BufRead>(
    okuyucu: &mut R,
    stop: &StopToken,
    on_parca: &dyn Fn(&str),
) -> Result<String, String> {
    let mut ham_metin = String::new();
    let mut parca_sayaci: usize = 0;
    let mut son_gonderim = Instant::now();
    let mut son_gonderilen_uzunluk: usize = 0;
    let mut satir = String::new();
    // Neden yarida kaldi; `done:true` gelince None.
    let mut kopma = Some("bağlantı erken kapandı".to_string());

    loop {
        if stop.state() == GuardState::Stopped {
            return Err("Durduruldu.".into());
        }

        satir.clear();
        let okunan = match okuyucu.read_line(&mut satir) {
            Ok(n) => n,
            Err(e) => {
                if stop.state() == GuardState::Stopped {
                    return Err("Durduruldu.".into());
                }
                kopma = Some(e.to_string());
                break;
            }
        };

        if stop.state() == GuardState::Stopped {
            return Err("Durduruldu.".into());
        }
        if okunan == 0 {
            break;
        }

        match ndjson_satir_ayristir(&satir) {
            Ok(Some(parca)) => {
                ham_metin.push_str(&parca);
                parca_sayaci += 1;

                let guncel_metin = think_temizle(&ham_metin);
                let sure_doldu = son_gonderim.elapsed() >= Duration::from_millis(AKIS_ARALIK_MS);
                if !guncel_metin.is_empty()
                    && guncel_metin.len() != son_gonderilen_uzunluk
                    && (parca_sayaci >= AKIS_PARCA_ESIGI || sure_doldu)
                {
                    on_parca(guncel_metin);
                    son_gonderilen_uzunluk = guncel_metin.len();
                    parca_sayaci = 0;
                    son_gonderim = Instant::now();
                }
            }
            Ok(None) => {}
            Err(hata) => return Err(hata),
        }
        if bitis_satiri_mi(&satir) {
            kopma = None;
            break;
        }
    }

    if stop.state() == GuardState::Stopped {
        return Err("Durduruldu.".into());
    }

    let temiz_son = think_temizle(&ham_metin).trim();
    // Bastaki bosluk kirpilinca uzunluk son gonderilenle ayni cikabilir.
    if !temiz_son.is_empty() && (parca_sayaci > 0 || temiz_son.len() != son_gonderilen_uzunluk) {
        on_parca(temiz_son);
    }

    match kopma {
        None => Ok(temiz_son.to_string()),
        Some(neden) if temiz_son.is_empty() => Err(format!("Cevap yarıda kesildi: {neden}")),
        Some(_) => Ok(format!("{temiz_son}\n\n{YARIM_NOTU}")),
    }
}

/// Ollama `/api/chat` ucundan gercek zamanli NDJSON akisiyle yanit alir.
/// Her ~80 ms veya 6 parcada bir `on_parca` geri cagrimini guncel temiz metinle tetikler.
/// `stop` durduruldugunda TCP akisini aninda kesip kapatir.
/// Istem ve cevap sigsin diye token penceresi; Turkce metinde token basina ~2,5 karakter.
/// Kisa isteklerde 4096 kalir: buyuk pencere VRAM yer.
pub(crate) fn baglam_boyu(karakter: usize) -> usize {
    (karakter * 2 / 5 + 2048).div_ceil(4096).clamp(1, 5) * 4096
}

pub fn ollama_akis_sor(
    ollama_url: &str,
    model: &str,
    sure: Value,
    sistem: &str,
    kullanici: &str,
    stop: &StopToken,
    on_parca: &dyn Fn(&str),
) -> Result<String, String> {
    if stop.state() == GuardState::Stopped {
        return Err("Durduruldu.".into());
    }

    let url = ollama_chat_url(ollama_url);
    let hedef = url_parcala(&url)?;
    let govde = json!({
        "model": model,
        "stream": true,
        "think": false,
        "keep_alive": sure,
        "options": {
            "num_ctx": baglam_boyu(sistem.chars().count() + kullanici.chars().count()),
            "temperature": 0.3
        },
        "messages": [
            {"role": "system", "content": sistem},
            {"role": "user", "content": kullanici}
        ]
    });
    let veri = serde_json::to_vec(&govde).map_err(|e| format!("İstek JSON oluşturulamadı: {e}"))?;

    // Ulasilamayan adres 10 sn bekletir; durdurma onu beklemesin.
    let (tx, rx) = std::sync::mpsc::channel();
    let (host, port) = (hedef.host.clone(), hedef.port);
    std::thread::Builder::new()
        .name("ollama-baglan".into())
        .spawn(move || {
            let _ = tx.send(tcp_baglan(&host, port, Duration::from_secs(BAGLANTI_ZAMAN_ASIMI_SN)));
        })
        .map_err(|e| format!("API bağlantısı başlatılamadı: {e}"))?;
    let mut akis = loop {
        match rx.recv_timeout(Duration::from_millis(50)) {
            Ok(r) => break r?,
            Err(RecvTimeoutError::Timeout) if stop.state() == GuardState::Stopped => return Err("Durduruldu.".into()),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Err("API bağlantısı kurulamadı.".into()),
        }
    };

    let mut istek = Vec::with_capacity(256 + veri.len());
    let _ = write!(
        istek,
        "POST {} HTTP/1.1\r\nHost: {}\r\nContent-Type: application/json\r\nAccept: application/x-ndjson, application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        hedef.yol,
        hedef.host_baslik,
        veri.len()
    );
    istek.extend_from_slice(&veri);

    akis.write_all(&istek)
        .map_err(|e| format!("İstek gönderilemedi: {e}"))?;
    akis.flush()
        .map_err(|e| format!("İstek gönderilemedi: {e}"))?;

    let son_zaman = Instant::now() + Duration::from_secs(TOPLAM_ZAMAN_ASIMI_SN);
    let mut okuyucu = BufReader::new(DurdurulabilirOkuyucu {
        akis,
        stop,
        son_zaman,
    });

    // HTTP durum satirini oku.
    let mut durum_satiri = String::new();
    let durum_n = okuyucu.read_line(&mut durum_satiri).map_err(|e| {
        if stop.state() == GuardState::Stopped {
            "Durduruldu.".to_string()
        } else {
            format!("HTTP durum satırı okunamadı: {e}")
        }
    })?;
    if durum_n == 0 {
        return Err("API bağlantısı boş yanıtla kapandı.".into());
    }
    let durum_kodu = durum_satiri
        .trim()
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .ok_or_else(|| format!("Geçersiz HTTP durum satırı: {}", durum_satiri.trim()))?;

    // HTTP yanit basliklarini oku ve chunked aktarimini tespit et.
    let mut chunked = false;
    loop {
        if stop.state() == GuardState::Stopped {
            return Err("Durduruldu.".into());
        }
        let mut baslik = String::new();
        let n = okuyucu.read_line(&mut baslik).map_err(|e| {
            if stop.state() == GuardState::Stopped {
                "Durduruldu.".to_string()
            } else {
                format!("HTTP başlığı okunamadı: {e}")
            }
        })?;
        if n == 0 || baslik == "\r\n" || baslik == "\n" {
            break;
        }
        if let Some((ad, deger)) = baslik.split_once(':') {
            if ad.trim().eq_ignore_ascii_case("transfer-encoding")
                && deger
                    .split(',')
                    .any(|p| p.trim().eq_ignore_ascii_case("chunked"))
            {
                chunked = true;
            }
        }
    }

    if !(200..300).contains(&durum_kodu) {
        let mut hata_bayt = Vec::new();
        if chunked {
            let ch = ChunkedOkuyucu::yeni(okuyucu);
            let _ = ch.take(1024).read_to_end(&mut hata_bayt);
        } else {
            let _ = okuyucu.take(1024).read_to_end(&mut hata_bayt);
        }
        let ozet = String::from_utf8_lossy(&hata_bayt);
        if let Err(err) = ndjson_satir_ayristir(&ozet) {
            return Err(err);
        }
        let kisa: String = ozet.trim().chars().take(240).collect();
        return Err(if kisa.is_empty() {
            format!("API bağlantı hatası: HTTP {durum_kodu}")
        } else {
            format!("API bağlantı hatası: HTTP {durum_kodu}: {kisa}")
        });
    }

    if chunked {
        let mut chunked_okuyucu = BufReader::new(ChunkedOkuyucu::yeni(okuyucu));
        akis_satirlari_isle(&mut chunked_okuyucu, stop, on_parca)
    } else {
        akis_satirlari_isle(&mut okuyucu, stop, on_parca)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn uzun_istem_kirpilmaz() {
        assert_eq!(baglam_boyu(300), 4096);
        assert_eq!(baglam_boyu(5_120), 4096);
        assert_eq!(baglam_boyu(14_000), 8192);
        assert_eq!(baglam_boyu(26_000), 16_384);
        assert_eq!(baglam_boyu(1_000_000), 20_480);
    }

    #[test]
    fn ollama_url_v1_soyulur() {
        assert_eq!(
            ollama_chat_url("http://127.0.0.1:11434/v1"),
            "http://127.0.0.1:11434/api/chat"
        );
        assert_eq!(
            ollama_chat_url("http://127.0.0.1:11434/v1/"),
            "http://127.0.0.1:11434/api/chat"
        );
        assert_eq!(
            ollama_chat_url("http://127.0.0.1:11434"),
            "http://127.0.0.1:11434/api/chat"
        );
        assert_eq!(
            ollama_chat_url("  http://localhost:11434/  "),
            "http://localhost:11434/api/chat"
        );
    }

    #[test]
    fn ndjson_parca_ayristirma() {
        let satir = r#"{"model":"qwen3","message":{"role":"assistant","content":"Merhaba"},"done":false}"#;
        assert_eq!(ndjson_satir_ayristir(satir), Ok(Some("Merhaba".into())));

        let bitti = r#"{"model":"qwen3","message":{"role":"assistant","content":""},"done":true}"#;
        assert_eq!(ndjson_satir_ayristir(bitti), Ok(None));

        assert_eq!(ndjson_satir_ayristir("   "), Ok(None));
        assert_eq!(ndjson_satir_ayristir("gecersiz json"), Ok(None));

        let hata = r#"{"error":"model 'yok' not found"}"#;
        let sonuc = ndjson_satir_ayristir(hata);
        assert!(sonuc.is_err());
        assert!(sonuc.unwrap_err().contains("not found"));
    }

    #[test]
    fn think_on_eki_temizlenir() {
        assert_eq!(
            think_temizle("<think>ic dusunce</think>\nMerhaba dunya"),
            "Merhaba dunya"
        );
        assert_eq!(
            think_temizle("  <think>adim 1\nadim 2</think>   Tamam."),
            "Tamam."
        );
        // Akis sirasinda henuz kapanmamis <think> blogu ekrana yansitilmaz.
        assert_eq!(think_temizle("<think>hala dusunuyor..."), "");
        assert_eq!(think_temizle("<thi"), "");
        // Acilis etiketi olmadan gelen kapanis etiketi de temizlenir.
        assert_eq!(think_temizle("gizli</think>Gercek yanit"), "Gercek yanit");
        // Normal metne dokunulmaz.
        assert_eq!(think_temizle("Normal Turkce yanit."), "Normal Turkce yanit.");
    }

    #[test]
    fn coklu_ndjson_akisi_birlesir() {
        let satirlar = [
            r#"{"message":{"content":"<think>"},"done":false}"#,
            r#"{"message":{"content":"planlama"},"done":false}"#,
            r#"{"message":{"content":"</think>\n"},"done":false}"#,
            r#"{"message":{"content":"Selam "},"done":false}"#,
            r#"{"message":{"content":"dostum!"},"done":false}"#,
            r#"{"message":{"content":""},"done":true}"#,
        ];

        let mut biriken = String::new();
        for s in satirlar {
            if let Some(p) = ndjson_satir_ayristir(s).unwrap() {
                biriken.push_str(&p);
            }
        }
        assert_eq!(think_temizle(&biriken), "Selam dostum!");
    }

    #[test]
    fn done_gelmeden_kopan_akis_basari_sayilmaz() {
        let isle = |ham: &str| akis_satirlari_isle(&mut ham.as_bytes(), &StopToken::new(), &|_| {});
        let parca = "{\"message\":{\"content\":\"Yarım cev\"},\"done\":false}\n";
        let son = "{\"message\":{\"content\":\"ap\"},\"done\":true}\n";
        assert_eq!(isle(&format!("{parca}{son}")).unwrap(), "Yarım cevap");
        assert_eq!(isle(parca).unwrap(), format!("Yarım cev\n\n{YARIM_NOTU}"));
        // Yarim kalan satir da metne karismaz.
        assert_eq!(isle(&format!("{parca}{{\"mess")).unwrap(), format!("Yarım cev\n\n{YARIM_NOTU}"));
        for bos in ["", "{\"message\":{\"content\":\"<think>plan\"},\"done\":false}\n"] {
            assert!(isle(bos).unwrap_err().contains("yarıda kesildi"));
        }
        // Bitti bilgisi geldiyse bos cevap hata degildir; karari cagiran verir.
        assert_eq!(isle("{\"message\":{\"content\":\"\"},\"done\":true}\n").unwrap(), "");

        // Okuma hatasi (sifirlanan baglanti, bozuk chunk) da kopmadir.
        let mut o = BufReader::new(parca.as_bytes().chain(ChunkedOkuyucu::yeni(&b"zz\r\n"[..])));
        let r = akis_satirlari_isle(&mut o, &StopToken::new(), &|_| {}).unwrap();
        assert!(r.ends_with(YARIM_NOTU), "{r}");
    }

    pub(crate) fn http_istek_oku(stream: &mut TcpStream) -> (String, Vec<u8>) {
        let mut okuyucu = BufReader::new(stream.try_clone().expect("stream klonlanamadi"));
        let mut ilk = String::new();
        okuyucu.read_line(&mut ilk).expect("istek satiri okunamadi");
        let mut len = 0usize;
        loop {
            let mut s = String::new();
            okuyucu.read_line(&mut s).expect("baslik okunamadi");
            if s == "\r\n" || s == "\n" || s.is_empty() {
                break;
            }
            if let Some((ad, deg)) = s.split_once(':') {
                if ad.trim().eq_ignore_ascii_case("content-length") {
                    len = deg.trim().parse().unwrap_or(0);
                }
            }
        }
        let mut govde = vec![0u8; len];
        if len > 0 {
            okuyucu.read_exact(&mut govde).expect("govde okunamadi");
        }
        (ilk.trim_end().to_string(), govde)
    }

    /// Tek istek kabul eden sahte Ollama; istegin JSON govdesini doner, `icerik` ile cevaplar.
    pub(crate) fn sahte_ollama(icerik: &'static str) -> (String, std::thread::JoinHandle<Value>) {
        let d = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1", d.local_addr().unwrap());
        let is = std::thread::spawn(move || loop {
            let (mut s, _) = d.accept().unwrap();
            // `ollama_hazir` yalniz baglanip kapatir.
            if s.peek(&mut [0u8; 1]).unwrap_or(0) == 0 {
                continue;
            }
            let (_, govde) = http_istek_oku(&mut s);
            let y = json!({"message": {"content": icerik}}).to_string();
            write!(s, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{y}", y.len()).unwrap();
            return serde_json::from_slice(&govde).unwrap();
        });
        (url, is)
    }

    fn chunk_yaz(stream: &mut TcpStream, veri: &str) {
        let baslik = format!("{:x}\r\n", veri.len());
        stream.write_all(baslik.as_bytes()).unwrap();
        stream.write_all(veri.as_bytes()).unwrap();
        stream.write_all(b"\r\n").unwrap();
        stream.flush().unwrap();
    }

    #[test]
    fn tcp_chunked_ndjson_akisi_canli_okunur() {
        use std::net::TcpListener;
        use std::sync::Mutex;
        use std::thread;

        let dinleyici = TcpListener::bind("127.0.0.1:0").expect("yerel port baglanamadi");
        let addr = dinleyici.local_addr().expect("yerel adres alinamadi");
        let taban = format!("http://127.0.0.1:{}/v1", addr.port());

        let sunucu = thread::spawn(move || {
            let (mut stream, _) = dinleyici.accept().expect("baglanti alinamadi");
            let (ilk, govde) = http_istek_oku(&mut stream);
            assert_eq!(ilk, "POST /api/chat HTTP/1.1");
            let istek_json: Value = serde_json::from_slice(&govde).expect("istek JSON degil");
            assert_eq!(istek_json["model"], "qwen3:8b");
            assert_eq!(istek_json["stream"], true);
            assert_eq!(istek_json["keep_alive"], "5m");

            let baslik = concat!(
                "HTTP/1.1 200 OK\r\n",
                "Content-Type: application/x-ndjson\r\n",
                "Transfer-Encoding: chunked\r\n",
                "Connection: close\r\n",
                "\r\n"
            );
            stream.write_all(baslik.as_bytes()).unwrap();
            stream.flush().unwrap();

            // <think> parcalari, coklu satirli parca ve iki chunk'a bolunmus satir.
            chunk_yaz(
                &mut stream,
                "{\"message\":{\"content\":\"<think>ic\"},\"done\":false}\n",
            );
            chunk_yaz(
                &mut stream,
                "{\"message\":{\"content\":\" plan</think> Mer\"},\"done\":false}\n",
            );
            chunk_yaz(
                &mut stream,
                concat!(
                    "{\"message\":{\"content\":\"ha\"},\"done\":false}\n",
                    "{\"message\":{\"content\":\"ba \"},\"done\":false}\n",
                    "{\"message\":{\"content\":\"du\"},\"done\":false}\n",
                    "{\"message\":{\"content\":\"ny\"},\"done\":false}\n",
                ),
            );
            // Tek NDJSON satiri iki chunk'a bolunerek gonderilir.
            chunk_yaz(&mut stream, "{\"message\":{\"content\":\"a");
            chunk_yaz(&mut stream, "!\"},\"done\":false}\n");
            chunk_yaz(
                &mut stream,
                "{\"message\":{\"content\":\"\"},\"done\":true}\n",
            );
            // Istemci `done:true` gorunce baglantiyi kapatmis olabilir.
            let _ = stream.write_all(b"0\r\n\r\n");
        });

        let stop = StopToken::new();
        let parcalar: Mutex<Vec<String>> = Mutex::new(Vec::new());
        let sonuc = ollama_akis_sor(&taban, "qwen3:8b", json!("5m"), "sistem", "selam", &stop, &|metin| {
            parcalar.lock().unwrap().push(metin.to_string());
        })
        .expect("chunked akis basarisiz");

        assert_eq!(sonuc, "Merhaba dunya!");
        let kaydedilen = parcalar.lock().unwrap();
        assert!(!kaydedilen.is_empty(), "on_parca en az bir kez cagrilmali");
        assert!(
            kaydedilen.iter().all(|p| !p.contains("<think>")),
            "<think> blogu ekrana sizmamali"
        );
        assert_eq!(kaydedilen.last().map(String::as_str), Some("Merhaba dunya!"));
        sunucu.join().unwrap();
    }

    #[test]
    fn tcp_raw_ndjson_ve_durdurma_calisir() {
        use std::net::TcpListener;
        use std::thread;

        // 1) Chunked olmayan ham NDJSON akisi
        let d1 = TcpListener::bind("127.0.0.1:0").expect("port baglanamadi");
        let a1 = d1.local_addr().unwrap();
        let h1 = thread::spawn(move || {
            let (mut s, _) = d1.accept().unwrap();
            let _ = http_istek_oku(&mut s);
            let yanit = concat!(
                "HTTP/1.1 200 OK\r\n",
                "Content-Type: application/x-ndjson\r\n",
                "Connection: close\r\n",
                "\r\n",
                "{\"message\":{\"content\":\"Ham \"},\"done\":false}\n",
                "{\"message\":{\"content\":\"akis\"},\"done\":false}\n",
                "{\"message\":{\"content\":\"\"},\"done\":true}\n"
            );
            s.write_all(yanit.as_bytes()).unwrap();
        });

        let stop1 = StopToken::new();
        let r1 = ollama_akis_sor(
            &format!("http://127.0.0.1:{}", a1.port()),
            "test",
            json!("5m"),
            "s",
            "k",
            &stop1,
            &|_| {},
        )
        .expect("ham akis basarisiz");
        assert_eq!(r1, "Ham akis");
        h1.join().unwrap();

        // 2) Akis ortasinda StopToken ile hizli iptal
        let d2 = TcpListener::bind("127.0.0.1:0").expect("port baglanamadi");
        let a2 = d2.local_addr().unwrap();
        let h2 = thread::spawn(move || {
            let (mut s, _) = d2.accept().unwrap();
            let _ = http_istek_oku(&mut s);
            let baslik = "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n";
            s.write_all(baslik.as_bytes()).unwrap();
            chunk_yaz(
                &mut s,
                "{\"message\":{\"content\":\"ilk\"},\"done\":false}\n",
            );
            // Istemci durdurup soketi kapatana kadar bekle (en fazla 2 sn).
            thread::sleep(Duration::from_millis(600));
        });

        let stop2 = StopToken::new();
        let stop2_klon = stop2.clone();
        let tetik = thread::spawn(move || {
            thread::sleep(Duration::from_millis(50));
            stop2_klon.stop();
        });

        let t0 = Instant::now();
        let err = ollama_akis_sor(
            &format!("http://127.0.0.1:{}", a2.port()),
            "test",
            json!("5m"),
            "s",
            "k",
            &stop2,
            &|_| {},
        )
        .unwrap_err();
        assert_eq!(err, "Durduruldu.");
        assert!(t0.elapsed() < Duration::from_secs(2));
        tetik.join().unwrap();
        h2.join().unwrap();
    }
}
