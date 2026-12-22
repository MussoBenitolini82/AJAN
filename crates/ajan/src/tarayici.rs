//! NOCA Browser Controller (CDP) ilhamiyla:
//! Chrome/Edge yerel Chrome DevTools Protocol (127.0.0.1:9222) aciksa sekmeleri aninda listeler;
//! kapaliysa acik tarayici pencerelerini UIA/Win32 uzerinden raporlar.
//! Bu yol yalniz okur. Ajan'in kendi profiliyle acilan ayri tarayicisi alt modullerdedir.
mod alan;
mod cdp;
mod surec;
mod surucu;

pub use surucu::AjanTarayici;

use motor::Engine;
use ortak::{Error, GuardState, Mode, StopToken};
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

/// `/tarayici`: Ajan'in ayri penceresini acar; `/tarayici kapat` kapatir.
pub fn komut_isle(engine: &Engine, arg: &str, stop: &StopToken) -> String {
    let Some(t) = engine.tarayici() else { return "Ajan tarayıcısı bu kurulumda yok.".into() };
    match guvenlik::fold(arg).as_str() {
        "kapat" => return if t.kapat() { "Ajan tarayıcısı kapandı.".into() } else { "Ajan tarayıcısı zaten kapalı.".into() },
        "" | "ac" => {}
        _ => return "Kullanım: `/tarayici` açar, `/tarayici kapat` kapatır.".into(),
    }
    match engine.mode() {
        Mode::DryRun => return "Deneme modu, tarayıcı açılmadı.".into(),
        _ if engine.status().only_app.is_some() => return "Yalnız seçili uygulama kullanılabilir; tarayıcı açılmadı.".into(),
        _ => {}
    }
    let kes = || match stop.state() {
        GuardState::Stopped => Err(Error::Stopped),
        _ => Ok(()),
    };
    match t.goster(&kes) {
        Ok(()) => "Ajan tarayıcısı açık. Bu, günlük tarayıcından ayrı bir penceredir: sitelere burada bir kez kendin giriş yap, \
                   parola, kart ve kod alanlarına ben dokunmam. Sonra “Ajan tarayıcısında … yap” diye isteyebilirsin."
            .into(),
        Err(Error::Stopped) => "Durduruldu.".into(),
        Err(Error::Blocked(s) | Error::Os(s) | Error::NotFound(s)) => format!("Ajan tarayıcısı açılamadı: {s}"),
        Err(e) => format!("Ajan tarayıcısı açılamadı: {e}"),
    }
}

/// Isteme yalniz gerektiginde eklenir: istek Ajan tarayicisini aniyorsa ya da pencere aciksa.
pub fn istem_notu(engine: &Engine, istek: &str) -> Option<&'static str> {
    (anildi_mi(istek) || engine.tarayici().is_some_and(|t| t.acik())).then_some(
        "Ajan'ın ayrı tarayıcı penceresi: istek \"Ajan tarayıcısında\" diyorsa ya da o pencerede süren işe aitse yalnız `tarayici` aracını kullan (ac/bak → sayfa_id ve no ile tikla/yaz).\n\
         Günlük tarayıcıdaki ve belirsiz işler öbür araçlarla yapılır. Parola, kart ve kod alanını kullanıcı doldurur; giriş gerekiyorsa ona söyle.\n",
    )
}

fn anildi_mi(istek: &str) -> bool {
    let f = guvenlik::fold(istek);
    ["ajan tarayicisi", "ajanin tarayicisi", "kendi tarayicin"].iter().any(|s| f.contains(s))
}

/// Ajan'in kendi penceresindeki sekmeler; kapaliysa bos.
fn ajan_sekmeleri(engine: &Engine) -> String {
    let Some(t) = engine.tarayici().filter(|t| t.acik()) else { return String::new() };
    let Ok(v) = t.sekmeler(&|| Ok(())) else { return String::new() };
    let satir = |s: &motor::dis::Sekme| format!("- **{}. {}** — {}\n", s.no, s.baslik, s.adres);
    format!("\n\n**Ajan tarayıcısı ({} sekme):**\n{}", v.len(), v.iter().take(15).map(satir).collect::<String>())
}

pub fn sekmeler_ozet(engine: &Engine) -> String {
    format!("{}{}", gunluk_sekmeler(engine), ajan_sekmeleri(engine)).trim_end().to_string()
}

fn gunluk_sekmeler(engine: &Engine) -> String {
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
    fn ajan_tarayicisi_istegi_aninda_komuta_kapilmaz() {
        for m in ["Ajan tarayıcısını aç", "Ajan tarayıcısında github.com'u aç", "Ajan tarayıcısında haberleri aç", "Ajan tarayıcısında yukarı kaydır"] {
            assert!(crate::aninda::sinifla(m).is_none(), "{m}");
            assert!(crate::aninda::onden_acilacak(m).is_none(), "{m}");
            assert_eq!(komut::Parser::new().parse(m, 0), komut::Parsed::NotInstant, "{m}");
        }
    }

    #[test]
    fn istem_notu_yalniz_ajan_tarayicisi_anilinca() {
        for m in ["Ajan tarayıcısında siparişlerime bak", "ajanın tarayıcısında ara", "kendi tarayıcında aç"] {
            assert!(anildi_mi(m), "{m}");
        }
        for m in ["Ajan, tarayıcıda açık sekmede gönder'e tıkla", "tarayıcıyı aç", "chrome'da ara", "ajandamı aç"] {
            assert!(!anildi_mi(m), "{m}");
        }
    }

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
