//! Dogrudan HTTP API dongusu: Ollama, OpenAI-uyumlu (LM Studio, OpenRouter, DeepSeek) ve Gemini REST API.
//! Windows'ta yerlesik WinHTTP API ile calisir; ek ag kutuphanesi gerektirmez.
use crate::ayarlar::Ayarlar;
use crate::model::{kisalt, Son, SORU_SINIRI, YANIT_SINIRI};
use motor::{Cancel, Engine};
use ortak::{GuardState, StopToken};
use serde_json::{json, Map, Value};
use std::net::{TcpStream, ToSocketAddrs};
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const EN_COK_ADIM: usize = 12;

/// Sohbet ve dosya modelleri son istekten sonra VRAM'de bu kadar kalir (qwen3:8b yaklasik 5,5 GB tutar).
pub const OLLAMA_KEEP_ALIVE: &str = "5m";

static OLLAMA_ONBELLEK: Mutex<Option<(String, Instant, bool)>> = Mutex::new(None);

/// Yerel Ollama sunucusunun acik olup olmadigini en cok 200 ms icinde kontrol eder (15 sn onbellekli).
pub fn ollama_hazir(ollama_url: &str) -> bool {
    if let Ok(g) = OLLAMA_ONBELLEK.lock() {
        if let Some((ref u, t, ok)) = *g {
            if u == ollama_url && t.elapsed() < Duration::from_secs(15) {
                return ok;
            }
        }
    }
    let host_port = ollama_url
        .trim()
        .strip_prefix("http://")
        .or_else(|| ollama_url.trim().strip_prefix("https://"))
        .unwrap_or(ollama_url.trim())
        .split('/')
        .next()
        .unwrap_or("127.0.0.1:11434");
    // `localhost` gibi adlar da cozulur; port yazilmadiysa Ollama'nin portu kullanilir.
    let adres = if host_port.rsplit(']').next().is_some_and(|s| s.contains(':')) { host_port.to_string() } else { format!("{host_port}:11434") };
    let ok = adres
        .to_socket_addrs()
        .is_ok_and(|mut a| a.any(|a| TcpStream::connect_timeout(&a, Duration::from_millis(200)).is_ok()));
    if let Ok(mut g) = OLLAMA_ONBELLEK.lock() {
        *g = Some((ollama_url.to_string(), Instant::now(), ok));
    }
    ok
}

/// Tasinabilir Ollama (uygulama yanindaki `ollama/ollama.exe`) varsa ve sunucu kapaliysa arka planda baslatir.
/// Model yuklenmez; ilk istekte yuklenir.
pub fn ollama_baslat_gerekirse(ayar: &Ayarlar) {
    if ollama_hazir(&ayar.ollama_url) {
        return;
    }
    let exe = std::env::current_exe().ok();
    let adaylar = [
        exe.as_deref().and_then(|p| p.parent()).map(|d| d.join("ollama").join("ollama.exe")),
        exe.as_deref().and_then(|p| p.parent()).map(|d| d.join("..").join("ollama").join("ollama.exe")),
    ];
    let Some(yol) = adaylar.into_iter().flatten().find(|p| p.exists()) else {
        return;
    };
    let modeller = std::env::var_os("OLLAMA_MODELS")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            yol.parent()
                .and_then(|d| d.parent())
                .map(|kok| kok.join("modeller").join("ollama"))
        });
    let mut cmd = Command::new(&yol);
    cmd.arg("serve")
        .env("OLLAMA_FLASH_ATTENTION", "1")
        .env("OLLAMA_KV_CACHE_TYPE", "q8_0");
    if let Some(ref m) = modeller {
        let _ = std::fs::create_dir_all(m);
        cmd.env("OLLAMA_MODELS", m);
    }
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    let _ = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    // Onbellegi temizle ki sonraki istek yeni acilan sunucuyu gorsun.
    if let Ok(mut g) = OLLAMA_ONBELLEK.lock() {
        *g = None;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApiTur {
    Ollama,
    OpenAi,
    GeminiApi,
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn yurut_api(
    tur: ApiTur,
    engine: &Engine,
    stop: &StopToken,
    ayar: &Ayarlar,
    istem: &str,
    arac_kullan: bool,
    soyle: &dyn Fn(&str),
    iz: &crate::model::Iz,
) -> Son {
    match tur {
        ApiTur::Ollama if !arac_kullan => {
            let sistem = "Türkçe konuşan yardımcı masaüstü asistanısın. Kısa, net ve doğrudan Türkçe yanıt ver.";
            match crate::akis::ollama_akis_sor(&ayar.ollama_url, &ayar.ollama_model, sistem, istem, stop, soyle) {
                Ok(m) => metni_sona_cevir(&m, false),
                Err(_) if stop.state() == GuardState::Stopped => Son::Durduruldu,
                Err(e) => Son::Olmadi(e),
            }
        }
        ApiTur::Ollama => {
            let url = format!("{}/chat/completions", ayar.ollama_url.trim_end_matches('/'));
            openai_dongu(engine, stop, &url, None, &ayar.ollama_model, istem, arac_kullan, iz)
        }
        ApiTur::OpenAi => {
            let taban = ayar.api_taban_url.trim().trim_end_matches('/');
            if taban.is_empty() {
                return Son::Olmadi("ayarlar.json içinde `api_taban_url` tanımlı değil.".into());
            }
            let url = if taban.ends_with("/chat/completions") {
                taban.to_string()
            } else {
                format!("{taban}/chat/completions")
            };
            let anahtar = ayar
                .api_anahtar
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .map(str::to_string)
                .or_else(|| std::env::var("OPENAI_API_KEY").ok().filter(|s| !s.trim().is_empty()));
            openai_dongu(engine, stop, &url, anahtar.as_deref(), &ayar.api_model, istem, arac_kullan, iz)
        }
        ApiTur::GeminiApi => {
            let anahtar = ayar
                .gemini_api_anahtar
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .map(str::to_string)
                .or_else(|| std::env::var("GEMINI_API_KEY").ok().filter(|s| !s.trim().is_empty()));
            let Some(anahtar) = anahtar else {
                return Son::Olmadi(
                    "Gemini API anahtarı yok. `ayarlar.json` içine `gemini_api_anahtar` ekle ya da GEMINI_API_KEY tanımla.".into(),
                );
            };
            gemini_dongu(engine, stop, &anahtar, &ayar.gemini_api_model, istem, iz)
        }
    }
}

/// NOCA model_compat.py ilhamiyla: yerel/kucuk modeller (Ollama Qwen vb.) icin arac semalarini sadeleştirir,
/// arka uctaki dogrulamayi bozmadan gereksiz sema gurultusunu atar.
fn openai_araclar(yerel_mi: bool) -> Value {
    let list = motor::mcp::tool_list();
    let arr = list.as_array().cloned().unwrap_or_default();
    Value::Array(
        arr.into_iter()
            .map(|t| {
                let desc = t["description"].as_str().unwrap_or_default();
                let kisa_desc = if yerel_mi {
                    desc.split('.').next().unwrap_or(desc).trim().to_string()
                } else {
                    desc.to_string()
                };
                let params = if yerel_mi {
                    sadelestir_sema(&t["inputSchema"])
                } else {
                    t["inputSchema"].clone()
                };
                json!({
                    "type": "function",
                    "function": {
                        "name": t["name"],
                        "description": kisa_desc,
                        "parameters": params,
                    }
                })
            })
            .collect(),
    )
}

fn sadelestir_sema(v: &Value) -> Value {
    match v {
        Value::Object(m) => {
            let mut o = Map::new();
            for (k, val) in m {
                if matches!(k.as_str(), "additionalProperties" | "minimum" | "maximum" | "minLength" | "maxLength" | "minItems" | "maxItems") {
                    continue;
                }
                o.insert(k.clone(), sadelestir_sema(val));
            }
            Value::Object(o)
        }
        Value::Array(a) => Value::Array(a.iter().map(sadelestir_sema).collect()),
        other => other.clone(),
    }
}

/// Mesajin metin boyu; goruntunun base64 verisi sayilmaz.
fn metin_boyu(m: &Value) -> usize {
    let goruntu: usize = m["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| p["image_url"]["url"].as_str())
        .map(str::len)
        .sum();
    m.to_string().len().saturating_sub(goruntu)
}

/// Bir turdaki butun arac cevaplari art arda, goruntuler onlardan sonra eklenir.
fn openai_sonuclari_ekle(mesajlar: &mut Vec<Value>, sonuclar: Vec<(String, Value)>) {
    let mut goruntuler = Vec::new();
    for (id, sonuc) in sonuclar {
        let (metin, goruntu) = arac_icerigi(&sonuc);
        mesajlar.push(json!({
            "role": "tool",
            "tool_call_id": id,
            "content": metin
        }));
        goruntuler.extend(goruntu);
    }
    for (mime, data) in goruntuler {
        mesajlar.push(json!({
            "role": "user",
            "content": [
                {"type": "text", "text": "Güncel ekran görüntüsü:"},
                {"type": "image_url", "image_url": {"url": format!("data:{mime};base64,{data}")}}
            ]
        }));
    }
}

/// `openai_sonuclari_ekle` gibi: once butun functionResponse'lar, sonra goruntuler.
fn gemini_sonuc_parcalari(sonuclar: Vec<(String, Value)>) -> Vec<Value> {
    let mut parcalar = Vec::new();
    let mut goruntuler = Vec::new();
    for (ad, sonuc) in sonuclar {
        let (metin, goruntu) = arac_icerigi(&sonuc);
        parcalar.push(json!({
            "functionResponse": {
                "name": ad,
                "response": {"result": metin}
            }
        }));
        goruntuler.extend(goruntu.map(|(mime, data)| json!({"inlineData": {"mimeType": mime, "data": data}})));
    }
    parcalar.extend(goruntuler);
    parcalar
}

/// NOCA context-compaction.md ilhamiyla:
/// 1) Eski turlardaki agir base64 ekran goruntulerini temizler (yalniz en son goruntu kalir).
/// 2) Toplam metin esigi asinca eski tamamlanmis turlari 5 bolumlu yapilandirilmis ozete sikistirir.
fn baglam_sikistir(mesajlar: &mut Vec<Value>, karakter_esigi: usize) {
    // 1) En son goruntu mesaji haric eski goruntuleri tek satirlik yer tutucuya indir.
    let son_goruntu = mesajlar
        .iter()
        .rposition(|m| m["content"].is_array());
    for (i, m) in mesajlar.iter_mut().enumerate() {
        if Some(i) != son_goruntu && m["content"].is_array() {
            m["content"] = json!("[Önceki ekran görüntüsü bağlam tasarrufu için sıkıştırıldı]");
        }
    }

    // 2) Metin toplami esigi asmiyorsa ya da cok az mesaj varsa dokunma.
    let toplam: usize = mesajlar.iter().map(metin_boyu).sum();
    if toplam <= karakter_esigi || mesajlar.len() <= 6 {
        return;
    }

    // Sistem (0), ilk gorev (1) ve son 3 mesaj korunur; aradakiler NOCA devir ozetine sikistirilir.
    let mut koru_son = mesajlar.len().saturating_sub(3);
    // Arac cevabi, cagrisini tasiyan assistant mesajindan ayrilmaz.
    while koru_son > 2 && mesajlar[koru_son]["role"] == "tool" {
        koru_son -= 1;
    }
    if koru_son <= 2 {
        return;
    }
    let mut adimlar = Vec::new();
    let mut hatalar = Vec::new();
    for m in &mesajlar[2..koru_son] {
        let rol = m["role"].as_str().unwrap_or("");
        if rol == "assistant" {
            if let Some(arr) = m["tool_calls"].as_array() {
                for c in arr {
                    if let Some(ad) = c["function"]["name"].as_str() {
                        adimlar.push(ad.to_string());
                    }
                }
            }
        } else if rol == "tool" {
            let ic = m["content"].as_str().unwrap_or("");
            if ic.contains("HATA:") || ic.contains("hata:") {
                hatalar.push(ic.chars().take(120).collect::<String>());
            }
        }
    }
    let ozet = format!(
        "[NOCA Bağlam Özeti — {} eski mesaj sıkıştırıldı]\n\
         - Uygulanan araçlar: {}\n\
         - Hatalar/uyarılar: {}\n\
         - Kural: Belirsiz kalan adımı körü körüne tekrarlama, önce güncel durumu doğrula.",
        koru_son - 2,
        if adimlar.is_empty() { "yok".into() } else { adimlar.join(" -> ") },
        if hatalar.is_empty() { "yok".into() } else { hatalar.join(" | ") }
    );
    mesajlar.splice(2..koru_son, [json!({"role": "user", "content": ozet})]);
}

fn gemini_araclar() -> Value {
    let list = motor::mcp::tool_list();
    let arr = list.as_array().cloned().unwrap_or_default();
    let decls: Vec<Value> = arr
        .into_iter()
        .map(|t| {
            json!({
                "name": t["name"],
                "description": t["description"],
                "parameters": temizle_gemini_sema(&t["inputSchema"]),
            })
        })
        .collect();
    json!([{"functionDeclarations": decls}])
}

/// Gemini REST API `additionalProperties` alanini kabul etmez; temizler.
fn temizle_gemini_sema(v: &Value) -> Value {
    match v {
        Value::Object(m) => {
            let mut o = Map::new();
            for (k, val) in m {
                if k == "additionalProperties" {
                    continue;
                }
                o.insert(k.clone(), temizle_gemini_sema(val));
            }
            Value::Object(o)
        }
        Value::Array(a) => Value::Array(a.iter().map(temizle_gemini_sema).collect()),
        other => other.clone(),
    }
}

fn arac_icerigi(sonuc: &Value) -> (String, Option<(String, String)>) {
    let mut parcalar = Vec::new();
    let mut goruntu = None;
    if let Some(arr) = sonuc["content"].as_array() {
        for c in arr {
            if let Some(t) = c["text"].as_str() {
                parcalar.push(t.to_string());
            } else if c["type"] == "image" {
                if let (Some(data), Some(mime)) = (c["data"].as_str(), c["mimeType"].as_str()) {
                    goruntu = Some((mime.to_string(), data.to_string()));
                }
            }
        }
    }
    let metin = if parcalar.is_empty() { sonuc.to_string() } else { parcalar.join("\n") };
    (metin, goruntu)
}

fn openai_govde(model: &str, mesajlar: &[Value], araclar: Option<&Value>, yerel_mi: bool) -> Value {
    let mut govde = json!({
        "model": model,
        "messages": mesajlar,
    });
    if let Some(a) = araclar {
        govde["tools"] = a.clone();
        govde["tool_choice"] = json!("auto");
    }
    if yerel_mi {
        govde["think"] = json!(false);
        govde["keep_alive"] = json!(OLLAMA_KEEP_ALIVE);
        govde["options"] = json!({
            "num_ctx": 4096,
            "temperature": if araclar.is_some() { 0.2 } else { 0.3 }
        });
    }
    govde
}

#[allow(clippy::too_many_arguments)]
fn openai_dongu(
    engine: &Engine,
    stop: &StopToken,
    url: &str,
    anahtar: Option<&str>,
    model: &str,
    istem: &str,
    arac_kullan: bool,
    iz: &crate::model::Iz,
) -> Son {
    let yerel_mi = url.contains("11434");
    let araclar = if arac_kullan { Some(openai_araclar(yerel_mi)) } else { None };
    let sistem = if arac_kullan {
        "Windows masaüstünde iş yapan yardımcısın. Yalnız verilen araçları kullan. \
         KANIT KURALI: Güncel ekranı/çıkış kodunu görmeden 'yaptım' deme; belirsiz kalan eylemi tekrarlamadan önce durumu doğrula. \
         Bitince kısa ve net Türkçe yaz; yapamayacağın kadar karmaşıksa yalnız DEVRET yaz."
    } else {
        "Türkçe konuşan yardımcı masaüstü asistanısın. Kısa, net ve doğrudan Türkçe yanıt ver."
    };
    let mut mesajlar = vec![
        json!({"role": "system", "content": sistem}),
        json!({"role": "user", "content": istem}),
    ];
    let mut basliklar = vec![("Content-Type".to_string(), "application/json".to_string())];
    if let Some(k) = anahtar {
        basliklar.push(("Authorization".into(), format!("Bearer {k}")));
    }
    let esik = if yerel_mi { 12_000 } else { 45_000 };
    let mut arac_calisti = false;

    for _ in 0..EN_COK_ADIM {
        if stop.state() == GuardState::Stopped {
            return Son::Durduruldu;
        }
        baglam_sikistir(&mut mesajlar, esik);
        let govde = openai_govde(model, &mesajlar, araclar.as_ref(), yerel_mi);
        let yanit = match http_post_json(stop, url, &basliklar, &govde) {
            Ok(v) => v,
            Err(_) if stop.state() == GuardState::Stopped => return Son::Durduruldu,
            Err(e) => return Son::Olmadi(e),
        };
        if let Some(err) = yanit.get("error") {
            let msg = err["message"].as_str().unwrap_or_else(|| err.as_str().unwrap_or("API hatası"));
            return Son::Olmadi(format!("API hatası: {msg}"));
        }
        let Some(mesaj) = yanit["choices"].get(0).and_then(|c| c.get("message")).cloned() else {
            return Son::Olmadi("API beklenmeyen cevap döndürdü.".into());
        };
        let cagrilar = mesaj["tool_calls"].as_array().cloned().unwrap_or_default();
        if cagrilar.is_empty() {
            return metni_sona_cevir(mesaj["content"].as_str().unwrap_or_default(), arac_calisti);
        }
        mesajlar.push(mesaj);
        let mut sonuclar = Vec::new();
        for c in cagrilar {
            if stop.state() == GuardState::Stopped {
                return Son::Durduruldu;
            }
            let id = c["id"].as_str().unwrap_or("call_1");
            let ad = c["function"]["name"].as_str().unwrap_or_default();
            let ham_arg = c["function"]["arguments"].as_str().unwrap_or("{}");
            let args: Map<String, Value> = serde_json::from_str(ham_arg).unwrap_or_default();
            iz.basladi(ad, &Value::Object(args.clone()), &|n| engine.element_name(n));
            let sonuc = arac_calistir(engine, stop, ad, args);
            // Kullanici elini cekse de is kendiliginden surmez.
            if let Some(son) = iz.bitti(stop, sonuc["isError"] == true) {
                return son;
            }
            arac_calisti = true;
            sonuclar.push((id.to_string(), sonuc));
        }
        openai_sonuclari_ekle(&mut mesajlar, sonuclar);
    }
    Son::Olmadi("Model çok fazla adım attı, iş bırakıldı.".into())
}

fn gemini_dongu(
    engine: &Engine,
    stop: &StopToken,
    anahtar: &str,
    model: &str,
    istem: &str,
    iz: &crate::model::Iz,
) -> Son {
    let url = format!("https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent");
    let basliklar = vec![
        ("Content-Type".to_string(), "application/json".to_string()),
        ("x-goog-api-key".to_string(), anahtar.to_string()),
    ];
    let araclar = gemini_araclar();
    let mut icerik = vec![json!({"role": "user", "parts": [{"text": istem}]})];
    let mut arac_calisti = false;

    for _ in 0..EN_COK_ADIM {
        if stop.state() == GuardState::Stopped {
            return Son::Durduruldu;
        }
        let govde = json!({
            "systemInstruction": {"parts": [{"text": "Windows masaüstünde iş yapan yardımcısın. Yalnız verilen araçları kullan, bitince kısa Türkçe tek cümle yaz."}]},
            "contents": icerik,
            "tools": araclar
        });
        let yanit = match http_post_json(stop, &url, &basliklar, &govde) {
            Ok(v) => v,
            Err(_) if stop.state() == GuardState::Stopped => return Son::Durduruldu,
            Err(e) => return Son::Olmadi(e),
        };
        if let Some(err) = yanit.get("error") {
            let msg = err["message"].as_str().unwrap_or("Gemini API hatası");
            return Son::Olmadi(format!("Gemini API hatası: {msg}"));
        }
        let Some(model_icerik) = yanit["candidates"].get(0).and_then(|c| c.get("content")).cloned() else {
            return Son::Olmadi("Gemini API cevap üretmedi.".into());
        };
        let parcalar = model_icerik["parts"].as_array().cloned().unwrap_or_default();
        let cagrilar: Vec<&Value> = parcalar.iter().filter(|p| p.get("functionCall").is_some()).collect();
        if cagrilar.is_empty() {
            let metin: String = parcalar
                .iter()
                .filter_map(|p| p["text"].as_str())
                .collect::<Vec<_>>()
                .join(" ");
            return metni_sona_cevir(&metin, arac_calisti);
        }
        icerik.push(model_icerik.clone());
        let mut sonuclar = Vec::new();
        for p in cagrilar {
            if stop.state() == GuardState::Stopped {
                return Son::Durduruldu;
            }
            let fc = &p["functionCall"];
            let ad = fc["name"].as_str().unwrap_or_default();
            let args = fc["args"].as_object().cloned().unwrap_or_default();
            iz.basladi(ad, &Value::Object(args.clone()), &|n| engine.element_name(n));
            let sonuc = arac_calistir(engine, stop, ad, args);
            // Kullanici elini cekse de is kendiliginden surmez.
            if let Some(son) = iz.bitti(stop, sonuc["isError"] == true) {
                return son;
            }
            arac_calisti = true;
            sonuclar.push((ad.to_string(), sonuc));
        }
        icerik.push(json!({"role": "user", "parts": gemini_sonuc_parcalari(sonuclar)}));
    }
    Son::Olmadi("Gemini API çok fazla adım attı, iş bırakıldı.".into())
}

/// Bos cevap ancak bir arac calistiysa "is bitti" sayilir.
fn metni_sona_cevir(m: &str, arac_calisti: bool) -> Son {
    // Qwen3/DeepSeek gibi modellerin olasi <think>...</think> bloklarini temizle.
    let temiz = if let Some((_, arka)) = m.split_once("</think>") { arka } else { m };
    let m = crate::ogrenilen::ayikla(temiz.trim());
    let m = m.trim();
    if let Some(q) = m.strip_prefix("SORU:") {
        return Son::Soru(kisalt(q.trim(), SORU_SINIRI));
    }
    if let Some(k) = m.strip_prefix("KOMUT:") {
        return Son::Komut { komut: crate::model::komut_satiri(k), aracli: arac_calisti };
    }
    if m.is_empty() && !arac_calisti {
        Son::Olmadi("Model boş cevap verdi.".into())
    } else if m.is_empty() {
        Son::Tamam("Tamam.".into())
    } else {
        Son::Tamam(kisalt(m, YANIT_SINIRI))
    }
}

const ISTEK_SURESI: Duration = Duration::from_secs(120);
const YOKLAMA: Duration = Duration::from_millis(50);

/// Istek ayri is parcaciginda yurur; durdurma cevabi beklemez, gec gelen cevap atilir.
fn http_post_json(stop: &StopToken, url: &str, basliklar: &[(String, String)], govde: &Value) -> Result<Value, String> {
    let veri = serde_json::to_vec(govde).map_err(|e| e.to_string())?;
    let (url, basliklar) = (url.to_string(), basliklar.to_vec());
    let (tx, rx) = channel();
    std::thread::Builder::new()
        .name("api-istek".into())
        .spawn(move || {
            let _ = tx.send(crate::winhttp::post_json(&url, &basliklar, &veri, ISTEK_SURESI));
        })
        .map_err(|e| format!("API isteği başlatılamadı: {e}"))?;
    let bas = Instant::now();
    loop {
        match rx.recv_timeout(YOKLAMA) {
            Ok(r) => return serde_json::from_slice(&r?).map_err(|e| format!("API JSON çözülemedi: {e}")),
            Err(RecvTimeoutError::Disconnected) => return Err("API isteği yarıda kesildi.".into()),
            Err(RecvTimeoutError::Timeout) if stop.state() == GuardState::Stopped => return Err("Durduruldu.".into()),
            // Ag katmaninin kendi siniri calismazsa diye.
            Err(RecvTimeoutError::Timeout) if bas.elapsed() > ISTEK_SURESI + Duration::from_secs(5) => {
                return Err("API zamanında cevap vermedi.".into());
            }
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}

/// Araci calistirir; gorev kesilirse suren arac da iptal edilir.
fn arac_calistir(engine: &Engine, stop: &StopToken, ad: &str, args: Map<String, Value>) -> Value {
    let cancel = Cancel::default();
    std::thread::scope(|s| {
        let is = s.spawn(|| motor::mcp::call_direct(engine, ad, args, &cancel));
        while !is.is_finished() {
            if stop.state() == GuardState::Stopped {
                cancel.cancel();
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        is.join().unwrap_or_else(|_| json!({"content":[{"type":"text","text":"HATA: araç içinde beklenmeyen hata; yeniden bak"}],"isError":true}))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arac_semalari_donusur() {
        let oa = openai_araclar(false);
        assert_eq!(oa.as_array().unwrap().len(), 18);
        let oa_yerel = openai_araclar(true);
        assert_eq!(oa_yerel.as_array().unwrap().len(), 18);
        assert!(!oa_yerel.to_string().contains("additionalProperties"));
        let gm = gemini_araclar();
        let decls = gm[0]["functionDeclarations"].as_array().unwrap();
        assert_eq!(decls.len(), 18);
        assert!(!gm.to_string().contains("additionalProperties"));
    }

    #[test]
    fn noca_baglam_sikistirma_eski_goruntuyu_ve_turlari_daraltir() {
        let mut m = vec![
            json!({"role":"system","content":"sys"}),
            json!({"role":"user","content":"gorev"}),
            json!({"role":"assistant","tool_calls":[{"function":{"name":"ekrani_gor"}}]}),
            json!({"role":"tool","content":"ok ".repeat(400)}),
            json!({"role":"user","content":[{"type":"image_url","image_url":{"url":"data:image/jpeg;base64,AAA"}}]}),
            json!({"role":"assistant","tool_calls":[{"function":{"name":"tikla"}}]}),
            json!({"role":"tool","content":"HATA: eski ekran"}),
            json!({"role":"user","content":[{"type":"image_url","image_url":{"url":"data:image/jpeg;base64,BBB"}}]}),
            json!({"role":"assistant","content":"son"}),
        ];
        baglam_sikistir(&mut m, 500);
        // Son tur (cagri, cevap, goruntu) bolunmeden kalir.
        assert_eq!(m.len(), 7);
        assert_eq!((&m[3]["role"], &m[4]["role"]), (&json!("assistant"), &json!("tool")));
        assert!(m[2]["content"].as_str().unwrap_or("").contains("NOCA Bağlam Özeti"));
        assert!(m.iter().any(|x| x["content"].is_array()), "son goruntu korunmali");
    }

    #[test]
    fn sonuc_ayristirma() {
        assert_eq!(metni_sona_cevir("SORU: Hangi pencere?", false), Son::Soru("Hangi pencere?".into()));
        assert_eq!(metni_sona_cevir("Yazdım.", true), Son::Tamam("Yazdım.".into()));
        assert_eq!(metni_sona_cevir("", true), Son::Tamam("Tamam.".into()));
        for bos in ["", "  \n", "<think>plan</think>"] {
            assert_eq!(metni_sona_cevir(bos, false), Son::Olmadi("Model boş cevap verdi.".into()), "{bos}");
        }
    }

    /// Her tool mesajinin hemen oncesinde, onu cagiran assistant'in turu olmali.
    fn ciftler_tam(m: &[Value]) -> bool {
        let mut acik: Vec<&str> = Vec::new();
        for x in m {
            match x["role"].as_str().unwrap() {
                "assistant" => {
                    acik = x["tool_calls"].as_array().into_iter().flatten().filter_map(|c| c["id"].as_str()).collect();
                }
                "tool" => {
                    let id = x["tool_call_id"].as_str().unwrap();
                    let Some(i) = acik.iter().position(|a| *a == id) else { return false };
                    acik.remove(i);
                }
                _ if !acik.is_empty() => return false,
                _ => {}
            }
        }
        true
    }

    #[test]
    fn sikistirma_arac_ciftini_bolmez() {
        // Son turdaki cagri sayisi degistikce kesme noktasi her yere dusebilir.
        for n in 1..=5 {
            let mut m = vec![json!({"role":"system","content":"s"}), json!({"role":"user","content":"g"})];
            for tur in 0..3 {
                let idler: Vec<String> = (0..n).map(|i| format!("c{tur}_{i}")).collect();
                let cagri: Vec<Value> = idler.iter().map(|i| json!({"id": i, "function": {"name": "tikla"}})).collect();
                m.push(json!({"role":"assistant","tool_calls": cagri}));
                m.extend(idler.iter().map(|i| json!({"role":"tool","tool_call_id": i,"content":"ok ".repeat(200)})));
            }
            assert!(ciftler_tam(&m));
            let once = m.len();
            baglam_sikistir(&mut m, 500);
            assert!(m.len() < once, "n={n}");
            assert!(ciftler_tam(&m), "n={n}: {m:?}");
        }
    }

    #[test]
    fn goruntu_verisi_metin_esigine_sayilmaz() {
        let mut m = vec![json!({"role":"system","content":"s"}), json!({"role":"user","content":"g"})];
        for i in 0..3 {
            m.push(json!({"role":"assistant","tool_calls":[{"id": format!("c{i}"), "function":{"name":"ekrani_gor"}}]}));
            m.push(json!({"role":"tool","tool_call_id": format!("c{i}"),"content":"ok"}));
        }
        let url = format!("data:image/jpeg;base64,{}", "A".repeat(200_000));
        m.push(json!({"role":"user","content":[{"type":"image_url","image_url":{"url": url}}]}));
        let once = m.clone();
        baglam_sikistir(&mut m, 12_000);
        assert_eq!(m, once);
    }

    #[test]
    fn goruntu_butun_arac_cevaplarindan_sonra_gelir() {
        let goruntulu = json!({"content":[{"type":"text","text":"bak"},{"type":"image","data":"AAA","mimeType":"image/jpeg"}]});
        let metin = json!({"content":[{"type":"text","text":"tamam"}]});
        let sonuclar = || vec![("a".to_string(), goruntulu.clone()), ("b".to_string(), metin.clone())];

        let mut m = vec![json!({"role":"assistant","tool_calls":[{"id":"a"},{"id":"b"}]})];
        openai_sonuclari_ekle(&mut m, sonuclar());
        let roller: Vec<&str> = m.iter().map(|x| x["role"].as_str().unwrap()).collect();
        assert_eq!(roller, ["assistant", "tool", "tool", "user"]);
        assert!(ciftler_tam(&m));
        assert_eq!(m[3]["content"][1]["image_url"]["url"], "data:image/jpeg;base64,AAA");

        let p = gemini_sonuc_parcalari(sonuclar());
        assert_eq!(p.len(), 3);
        assert_eq!((&p[0]["functionResponse"]["name"], &p[1]["functionResponse"]["name"]), (&json!("a"), &json!("b")));
        assert_eq!(p[2]["inlineData"]["data"], "AAA");
    }

    #[test]
    fn keep_alive_yalniz_yerel_modele_gider() {
        let g = openai_govde("m", &[], None, true);
        assert_eq!((&g["keep_alive"], &g["options"]["temperature"]), (&json!("5m"), &json!(0.3)));
        let g = openai_govde("m", &[], Some(&json!([])), false);
        assert!(g.get("keep_alive").is_none() && g.get("options").is_none());
        assert_eq!(g["tool_choice"], "auto");
    }

    /// Acilista sunucuya yalniz baglanilir; model yukleten istek gitmez.
    #[test]
    fn sunucu_baslatma_model_yuklemez() {
        use std::io::Read;
        let d = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let ayar = Ayarlar { ollama_url: format!("http://{}/v1", d.local_addr().unwrap()), ..Ayarlar::default() };
        ollama_baslat_gerekirse(&ayar);
        let (mut s, _) = d.accept().unwrap();
        let mut gelen = Vec::new();
        s.read_to_end(&mut gelen).unwrap();
        assert!(gelen.is_empty());
        d.set_nonblocking(true).unwrap();
        assert!(d.accept().is_err(), "baska baglanti yok");
    }
}
