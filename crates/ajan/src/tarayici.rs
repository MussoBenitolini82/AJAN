//! NOCA Browser Controller (CDP) ilhamiyla:
//! Chrome/Edge yerel Chrome DevTools Protocol (127.0.0.1:9222) aciksa sekmeleri aninda listeler;
//! kapaliysa acik tarayici pencerelerini UIA/Win32 uzerinden raporlar.
use motor::Engine;
use serde_json::Value;
use std::net::TcpStream;
use std::time::Duration;

const CDP_ADRES: &str = "127.0.0.1:9222";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sekme {
    pub baslik: String,
    pub url: String,
}

pub fn cdp_acik_mi() -> bool {
    CDP_ADRES
        .parse()
        .ok()
        .and_then(|addr| TcpStream::connect_timeout(&addr, Duration::from_millis(200)).ok())
        .is_some()
}

pub fn cdp_sekmeler() -> Option<Vec<Sekme>> {
    if !cdp_acik_mi() {
        return None;
    }
    let bayt = crate::yerel_http::get_bytes("http://127.0.0.1:9222/json/list", Duration::from_secs(2)).ok()?;
    coz_cdp_json(&bayt)
}

fn coz_cdp_json(bayt: &[u8]) -> Option<Vec<Sekme>> {
    let arr: Vec<Value> = serde_json::from_slice(bayt).ok()?;
    let sekmeler: Vec<Sekme> = arr
        .into_iter()
        .filter(|v| v["type"].as_str() == Some("page"))
        .filter_map(|v| {
            let url = v["url"].as_str()?.trim().to_string();
            if url.starts_with("devtools://") || url.starts_with("chrome-extension://") {
                return None;
            }
            let baslik = v["title"].as_str().unwrap_or("(başlıksız)").trim().to_string();
            Some(Sekme { baslik, url })
        })
        .collect();
    Some(sekmeler)
}

pub fn sekmeler_ozet(engine: &Engine) -> String {
    if let Some(sekmeler) = cdp_sekmeler() {
        if sekmeler.is_empty() {
            return "Tarayıcı CDP bağlı ama açık sayfa sekmesi yok.".into();
        }
        let mut out = format!("**Açık Tarayıcı Sekmeleri (CDP — {} sekme):**\n", sekmeler.len());
        for (i, s) in sekmeler.iter().take(15).enumerate() {
            out.push_str(&format!("- **{}. {}** — {}\n", i + 1, s.baslik, s.url));
        }
        return out.trim_end().to_string();
    }

    // CDP kapaliysa acik tarayici pencerelerini goster.
    let tarayicilar = ["chrome", "msedge", "brave", "firefox", "opera"];
    let pencereler = engine.windows().unwrap_or_default();
    let acik: Vec<_> = pencereler
        .into_iter()
        .filter(|w| {
            let e = w.exe.to_ascii_lowercase();
            tarayicilar.iter().any(|t| e.contains(t))
        })
        .collect();
    if acik.is_empty() {
        return "Açık tarayıcı penceresi bulunamadı.".into();
    }
    let mut out = format!("**Açık Tarayıcı Pencereleri ({} pencere):**\n", acik.len());
    for (i, w) in acik.iter().take(10).enumerate() {
        out.push_str(&format!("- **{}. {}** (`{}`)\n", i + 1, w.title, w.exe));
    }
    out.push_str("\n*Tüm sekmeleri tek tek görmek için Chrome'u `--remote-debugging-port=9222` ile açabilirsin.*");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cdp_json_ayiklanir() {
        let ham = r#"[
            {"type":"page","title":"Örnek","url":"https://example.com"},
            {"type":"background_page","title":"bg","url":"chrome-extension://abc"},
            {"type":"page","title":"DevTools","url":"devtools://devtools/bundled/inspector.html"}
        ]"#
        .as_bytes();
        let s = coz_cdp_json(ham).unwrap();
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].baslik, "Örnek");
    }
}
