//! Dogrudan HTTP API dongusu: Ollama, OpenAI-uyumlu (LM Studio, OpenRouter, DeepSeek) ve Gemini REST API.
//! Windows'ta yerlesik `curl.exe` ile calisir; ek ag kutuphanesi gerektirmez.
use crate::ayarlar::Ayarlar;
use crate::model::Son;
use motor::Engine;
use ortak::{GuardState, StopToken};
use serde_json::{json, Map, Value};
use std::io::Write;
use std::net::TcpStream;
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const EN_COK_ADIM: usize = 12;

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
    let ok = host_port
        .parse()
        .ok()
        .and_then(|addr| TcpStream::connect_timeout(&addr, Duration::from_millis(200)).ok())
        .is_some();
    if let Ok(mut g) = OLLAMA_ONBELLEK.lock() {
        *g = Some((ollama_url.to_string(), Instant::now(), ok));
    }
    ok
}

/// Tasinabilir Ollama (uygulama yanindaki `ollama/ollama.exe`) varsa ve sunucu kapaliysa arka planda baslatir.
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
    cmd.arg("serve");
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

/// Yerel Ollama modelini GPU VRAM'de onceden isitir (ilk soruda 0 sn soguk yukleme).
pub fn ollama_isit(ayar: &Ayarlar) {
    ollama_baslat_gerekirse(ayar);
    for _ in 0..10 {
        if ollama_hazir(&ayar.ollama_url) {
            break;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    if !ollama_hazir(&ayar.ollama_url) {
        return;
    }
    let taban = ayar.ollama_url.trim_end_matches('/').trim_end_matches("/v1");
    let url = format!("{taban}/api/generate");
    let govde = json!({
        "model": ayar.ollama_model,
        "prompt": "",
        "keep_alive": "30m"
    });
    let _ = crate::yerel_http::post_json(&url, &govde, Duration::from_secs(30));
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApiTur {
    Ollama,
    OpenAi,
    GeminiApi,
}

pub fn yurut_api(
    tur: ApiTur,
    engine: &Engine,
    stop: &StopToken,
    ayar: &Ayarlar,
    istem: &str,
    arac_kullan: bool,
    soyle: &dyn Fn(&str),
) -> Son {
    match tur {
        ApiTur::Ollama if !arac_kullan => {
            let sistem = "Türkçe konuşan yardımcı masaüstü asistanısın. Kısa, net ve doğrudan Türkçe yanıt ver.";
            match crate::akis::ollama_akis_sor(&ayar.ollama_url, &ayar.ollama_model, sistem, istem, stop, soyle) {
                Ok(m) => metni_sona_cevir(&m),
                Err(_) if stop.state() == GuardState::Stopped => Son::Durduruldu,
                Err(e) => Son::Olmadi(e),
            }
        }
        ApiTur::Ollama => {
            let url = format!("{}/chat/completions", ayar.ollama_url.trim_end_matches('/'));
            openai_dongu(engine, stop, &url, None, &ayar.ollama_model, istem, arac_kullan)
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
            openai_dongu(engine, stop, &url, anahtar.as_deref(), &ayar.api_model, istem, arac_kullan)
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
            gemini_dongu(engine, stop, &anahtar, &ayar.gemini_api_model, istem)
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
    let toplam: usize = mesajlar.iter().map(|m| m.to_string().len()).sum();
    if toplam <= karakter_esigi || mesajlar.len() <= 6 {
        return;
    }

    // Sistem (0), ilk gorev (1) ve son 3 mesaj korunur; aradakiler NOCA devir ozetine sikistirilir.
    let koru_son = mesajlar.len().saturating_sub(3);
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

fn openai_dongu(
    engine: &Engine,
    stop: &StopToken,
    url: &str,
    anahtar: Option<&str>,
    model: &str,
    istem: &str,
    arac_kullan: bool,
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

    for _ in 0..EN_COK_ADIM {
        if stop.state() == GuardState::Stopped {
            return Son::Durduruldu;
        }
        baglam_sikistir(&mut mesajlar, esik);
        let mut govde = json!({
            "model": model,
            "messages": mesajlar,
        });
        if let Some(ref a) = araclar {
            govde["tools"] = a.clone();
            govde["tool_choice"] = json!("auto");
        }
        if url.contains("11434") {
            govde["think"] = json!(false);
            govde["keep_alive"] = json!("30m");
            govde["options"] = json!({
                "num_ctx": 4096,
                "temperature": if arac_kullan { 0.2 } else { 0.3 }
            });
        }
        let yanit = match http_post_json(url, &basliklar, &govde) {
            Ok(v) => v,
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
            return metni_sona_cevir(mesaj["content"].as_str().unwrap_or_default());
        }
        mesajlar.push(mesaj);
        for c in cagrilar {
            if stop.state() == GuardState::Stopped {
                return Son::Durduruldu;
            }
            let id = c["id"].as_str().unwrap_or("call_1");
            let ad = c["function"]["name"].as_str().unwrap_or_default();
            let ham_arg = c["function"]["arguments"].as_str().unwrap_or("{}");
            let args: Map<String, Value> = serde_json::from_str(ham_arg).unwrap_or_default();
            let sonuc = motor::mcp::call_direct(engine, ad, args);
            let (metin, goruntu) = arac_icerigi(&sonuc);
            mesajlar.push(json!({
                "role": "tool",
                "tool_call_id": id,
                "content": metin
            }));
            if let Some((mime, data)) = goruntu {
                mesajlar.push(json!({
                    "role": "user",
                    "content": [
                        {"type": "text", "text": "Güncel ekran görüntüsü:"},
                        {"type": "image_url", "image_url": {"url": format!("data:{mime};base64,{data}")}}
                    ]
                }));
            }
        }
    }
    Son::Olmadi("Model çok fazla adım attı, iş bırakıldı.".into())
}

fn gemini_dongu(
    engine: &Engine,
    stop: &StopToken,
    anahtar: &str,
    model: &str,
    istem: &str,
) -> Son {
    let url = format!("https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent");
    let basliklar = vec![
        ("Content-Type".to_string(), "application/json".to_string()),
        ("x-goog-api-key".to_string(), anahtar.to_string()),
    ];
    let araclar = gemini_araclar();
    let mut icerik = vec![json!({"role": "user", "parts": [{"text": istem}]})];

    for _ in 0..EN_COK_ADIM {
        if stop.state() == GuardState::Stopped {
            return Son::Durduruldu;
        }
        let govde = json!({
            "systemInstruction": {"parts": [{"text": "Windows masaüstünde iş yapan yardımcısın. Yalnız verilen araçları kullan, bitince kısa Türkçe tek cümle yaz."}]},
            "contents": icerik,
            "tools": araclar
        });
        let yanit = match http_post_json(&url, &basliklar, &govde) {
            Ok(v) => v,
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
            return metni_sona_cevir(&metin);
        }
        icerik.push(model_icerik.clone());
        let mut cevap_parcalari = Vec::new();
        for p in cagrilar {
            if stop.state() == GuardState::Stopped {
                return Son::Durduruldu;
            }
            let fc = &p["functionCall"];
            let ad = fc["name"].as_str().unwrap_or_default();
            let args = fc["args"].as_object().cloned().unwrap_or_default();
            let sonuc = motor::mcp::call_direct(engine, ad, args);
            let (metin, goruntu) = arac_icerigi(&sonuc);
            cevap_parcalari.push(json!({
                "functionResponse": {
                    "name": ad,
                    "response": {"result": metin}
                }
            }));
            if let Some((mime, data)) = goruntu {
                cevap_parcalari.push(json!({
                    "inlineData": {"mimeType": mime, "data": data}
                }));
            }
        }
        icerik.push(json!({"role": "user", "parts": cevap_parcalari}));
    }
    Son::Olmadi("Gemini API çok fazla adım attı, iş bırakıldı.".into())
}

fn metni_sona_cevir(m: &str) -> Son {
    // Qwen3/DeepSeek gibi modellerin olasi <think>...</think> bloklarini temizle.
    let temiz = if let Some((_, arka)) = m.split_once("</think>") { arka } else { m };
    let m = temiz.trim();
    if let Some(q) = m.strip_prefix("SORU:") {
        return Son::Soru(q.trim().chars().take(400).collect());
    }
    if m.is_empty() {
        Son::Tamam("Tamam.".into())
    } else {
        Son::Tamam(m.chars().take(400).collect())
    }
}

fn http_post_json(url: &str, basliklar: &[(String, String)], govde: &Value) -> Result<Value, String> {
    let mut cmd = Command::new(if cfg!(windows) { "curl.exe" } else { "curl" });
    cmd.args(["--silent", "--show-error", "--max-time", "120", "-X", "POST", url, "--data-binary", "@-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    for (k, v) in basliklar {
        cmd.args(["-H", &format!("{k}: {v}")]);
    }
    let mut child = cmd.spawn().map_err(|e| format!("curl.exe başlatılamadı: {e}"))?;
    let veri = serde_json::to_vec(govde).map_err(|e| e.to_string())?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(&veri).map_err(|e| format!("İstek gönderilemedi: {e}"))?;
    }
    let out = child.wait_with_output().map_err(|e| format!("API yanıtı okunamadı: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!("API bağlantı hatası: {}", err.trim()));
    }
    serde_json::from_slice(&out.stdout).map_err(|e| format!("API JSON çözülemedi: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arac_semalari_donusur() {
        let oa = openai_araclar(false);
        assert_eq!(oa.as_array().unwrap().len(), 17);
        let oa_yerel = openai_araclar(true);
        assert_eq!(oa_yerel.as_array().unwrap().len(), 17);
        assert!(!oa_yerel.to_string().contains("additionalProperties"));
        let gm = gemini_araclar();
        let decls = gm[0]["functionDeclarations"].as_array().unwrap();
        assert_eq!(decls.len(), 17);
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
        assert!(m.len() <= 6, "len={}", m.len());
        assert!(m[2]["content"].as_str().unwrap_or("").contains("NOCA Bağlam Özeti"));
        assert!(m.iter().any(|x| x["content"].is_array()), "son goruntu korunmali");
    }

    #[test]
    fn sonuc_ayristirma() {
        assert_eq!(metni_sona_cevir("SORU: Hangi pencere?"), Son::Soru("Hangi pencere?".into()));
        assert_eq!(metni_sona_cevir("Yazdım."), Son::Tamam("Yazdım.".into()));
        assert_eq!(metni_sona_cevir(""), Son::Tamam("Tamam.".into()));
    }
}
