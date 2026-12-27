//! Canli NVIDIA GPU VRAM izleyici ve tek tikla Ollama VRAM bosaltici (`/vram`, `/vram bosalt`).
//! Ek ag kutuphanesi gerektirmez; Windows'ta `nvidia-smi` ve dahili `yerel_http` istemcisi ile calisir.

use serde::Serialize;
use serde_json::{json, Value};
#[cfg(windows)]
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::time::Duration;

#[cfg(windows)]
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const VARSAYILAN_OLLAMA: &str = "http://127.0.0.1:11434";

/// GPU bellek durumu ve o an Ollama tarafindan VRAM'de tutulan modeller.
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct GpuDurum {
    pub ad: String,
    pub kullanilan_mb: u64,
    pub toplam_mb: u64,
    pub yuklu_modeller: Vec<(String, u64)>,
}

/// Canli GPU VRAM kullanimini (`nvidia-smi`) ve Ollama'da yuklu modelleri (`/api/ps`) sorgular.
pub fn durum(ollama_url: &str) -> GpuDurum {
    let (ad, kullanilan_mb, toplam_mb) = nvidia_smi_oku().unwrap_or_else(|| (String::new(), 0, 0));
    let yuklu_modeller = ollama_yuklu_modeller(ollama_url);
    GpuDurum {
        ad,
        kullanilan_mb,
        toplam_mb,
        yuklu_modeller,
    }
}

/// Ollama'da yuklu tum modelleri `keep_alive: 0` ile aninda VRAM'den bosaltir.
/// SolidWorks veya oyun acmadan once tek tikla/komutla GPU bellegini serbest birakmak icindir.
pub fn vram_bosalt(ollama_url: &str) -> String {
    let once = durum(ollama_url);
    if once.yuklu_modeller.is_empty() {
        return if once.toplam_mb > 0 {
            let yuzde = yuzde_hesapla(once.kullanilan_mb, once.toplam_mb);
            format!(
                "Ollama belleğinde yüklü model yok.\nGPU ({}): {} / {} MB (%{yuzde}).",
                once.ad, once.kullanilan_mb, once.toplam_mb
            )
        } else {
            "Ollama belleğinde yüklü model yok.".into()
        };
    }

    let base = ollama_base(ollama_url);
    let mut bosaltilan = Vec::new();
    let mut basarisiz = Vec::new();

    for (model_ad, mb) in &once.yuklu_modeller {
        if model_bosalt(&base, model_ad) {
            if *mb > 0 {
                bosaltilan.push(format!("{model_ad} ({mb} MB)"));
            } else {
                bosaltilan.push(model_ad.clone());
            }
        } else {
            basarisiz.push(model_ad.clone());
        }
    }

    // Surucunun VRAM sayfalarini serbest birakmasi icin kisa bekleme.
    std::thread::sleep(Duration::from_millis(350));
    let sonra = durum(ollama_url);

    let mut satirlar = Vec::new();
    if !bosaltilan.is_empty() {
        satirlar.push(format!("VRAM boşaltıldı: {}.", bosaltilan.join(", ")));
    }
    if !basarisiz.is_empty() {
        satirlar.push(format!("Boşaltılamayan: {}.", basarisiz.join(", ")));
    }
    if sonra.toplam_mb > 0 {
        let yuzde = yuzde_hesapla(sonra.kullanilan_mb, sonra.toplam_mb);
        let gpu_ad = if sonra.ad.is_empty() { "GPU" } else { &sonra.ad };
        if once.toplam_mb > 0 && once.kullanilan_mb != sonra.kullanilan_mb {
            satirlar.push(format!(
                "{gpu_ad}: {} MB → {} / {} MB (%{yuzde}).",
                once.kullanilan_mb, sonra.kullanilan_mb, sonra.toplam_mb
            ));
        } else {
            satirlar.push(format!(
                "{gpu_ad}: {} / {} MB (%{yuzde}).",
                sonra.kullanilan_mb, sonra.toplam_mb
            ));
        }
    }
    if !sonra.yuklu_modeller.is_empty() {
        let kalan: Vec<String> = sonra
            .yuklu_modeller
            .iter()
            .map(|(ad, mb)| format!("{ad} ({mb} MB)"))
            .collect();
        satirlar.push(format!("Hâlâ yüklü: {}.", kalan.join(", ")));
    } else if basarisiz.is_empty() {
        satirlar.push("SolidWorks ve oyunlar için hazır.".into());
    }

    satirlar.join("\n")
}

/// `/vram` ve `/vram bosalt` komutlarini isler.
/// Hem yalniz alt argumani (`""`, `"bosalt"`) hem de tam komutu (`"/vram"`, `"/vram bosalt"`) kabul eder.
pub fn komut_isle(ollama_url: &str, arg: &str) -> String {
    let norm = turkce_sade(arg);
    let alt = norm
        .strip_prefix("/vram")
        .or_else(|| norm.strip_prefix("vram"))
        .unwrap_or(&norm)
        .trim();

    match alt {
        "" | "durum" | "bilgi" | "goster" | "ozet" => format!("{}\n{}", durum_ozet(&durum(ollama_url)), crate::dinamik::durum()),
        "bosalt" | "temizle" | "unload" | "serbest" | "kapat" => {
            crate::dinamik::elle(true);
            vram_bosalt(ollama_url)
        }
        "otomatik" | "devam" => {
            crate::dinamik::elle(false);
            crate::dinamik::durum().into()
        }
        _ => "Kullanım: `/vram` (canlı GPU/VRAM durumu) veya `/vram bosalt` (yüklü Ollama modellerini bellekten boşalt).".into(),
    }
}

/// `GpuDurum` yapisini kullaniciya gosterilecek kisa Turkce ozete cevirir.
pub fn durum_ozet(d: &GpuDurum) -> String {
    let mut satirlar = Vec::new();
    if d.toplam_mb > 0 {
        let yuzde = yuzde_hesapla(d.kullanilan_mb, d.toplam_mb);
        let ad = if d.ad.is_empty() { "NVIDIA GPU" } else { &d.ad };
        satirlar.push(format!("**{ad}** — VRAM: {} / {} MB (%{yuzde})", d.kullanilan_mb, d.toplam_mb));
    } else {
        satirlar.push("NVIDIA GPU bilgisi alınamadı (`nvidia-smi` yanıt vermedi).".into());
    }

    if d.yuklu_modeller.is_empty() {
        satirlar.push("Yüklü Ollama modeli yok.".into());
    } else {
        let liste: Vec<String> = d
            .yuklu_modeller
            .iter()
            .map(|(ad, mb)| {
                if *mb > 0 {
                    format!("`{ad}` ({mb} MB)")
                } else {
                    format!("`{ad}` (CPU)")
                }
            })
            .collect();
        satirlar.push(format!("Yüklü modeller: {}", liste.join(", ")));
        satirlar.push("Boşaltmak için: `/vram bosalt`".into());
    }

    satirlar.join("\n")
}

/// `ollama_url` (or. `http://127.0.0.1:11434/v1`) adresinden Ollama kok adresini cikarir.
pub(crate) fn ollama_base(ollama_url: &str) -> String {
    let t = ollama_url.trim().trim_end_matches('/');
    if t.is_empty() {
        return VARSAYILAN_OLLAMA.to_string();
    }
    let temiz = t
        .strip_suffix("/v1")
        .or_else(|| t.strip_suffix("/api"))
        .unwrap_or(t)
        .trim_end_matches('/');
    if temiz.is_empty() {
        VARSAYILAN_OLLAMA.to_string()
    } else {
        temiz.to_string()
    }
}

/// `nvidia-smi --query-gpu=name,memory.used,memory.total --format=csv,noheader,nounits` ciktisini cozer.
pub(crate) fn parse_nvidia_smi_csv(csv: &str) -> Option<(String, u64, u64)> {
    for line in csv.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let parts: Vec<&str> = line.split(',').collect();
        if parts.len() < 3 {
            continue;
        }
        let ad = parts[0].trim();
        let Some(kullanilan) = parse_mb(parts[1]) else { continue };
        let Some(toplam) = parse_mb(parts[2]) else { continue };
        if !ad.is_empty() && toplam > 0 {
            return Some((ad.to_string(), kullanilan, toplam));
        }
    }
    None
}

/// Ollama `GET /api/ps` JSON yanitindan `(model_adi, vram_mb)` listesini cikarir.
pub(crate) fn parse_ollama_ps(json_str: &str) -> Vec<(String, u64)> {
    let Ok(val) = serde_json::from_str::<Value>(json_str) else {
        return Vec::new();
    };
    let Some(models) = val.get("models").and_then(Value::as_array) else {
        return Vec::new();
    };

    let mut out = Vec::with_capacity(models.len());
    for m in models {
        let ad = m
            .get("name")
            .and_then(Value::as_str)
            .or_else(|| m.get("model").and_then(Value::as_str))
            .map(str::trim)
            .unwrap_or_default();
        if ad.is_empty() {
            continue;
        }
        let size_vram = m.get("size_vram").and_then(Value::as_u64).unwrap_or(0);
        let mb = bytes_to_mb(size_vram);
        out.push((ad.to_string(), mb));
    }
    out
}

fn bytes_to_mb(bytes: u64) -> u64 {
    if bytes == 0 {
        0
    } else {
        (bytes.saturating_add(524_288)) / 1_048_576
    }
}

fn parse_mb(raw: &str) -> Option<u64> {
    let token = raw.trim().split_whitespace().next()?;
    if let Ok(v) = token.parse::<u64>() {
        return Some(v);
    }
    token.parse::<f64>().ok().filter(|f| f.is_finite() && *f >= 0.0).map(|f| f.round() as u64)
}

fn yuzde_hesapla(kullanilan: u64, toplam: u64) -> u64 {
    if toplam == 0 {
        0
    } else {
        ((kullanilan.saturating_mul(100)) + (toplam / 2)) / toplam
    }
}

fn gizli_komut(prog: &str) -> Command {
    let mut cmd = Command::new(prog);
    #[cfg(windows)]
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd
}

pub(crate) const SORGU_SURESI: Duration = Duration::from_secs(5);

/// Basarili komutun ciktisi. Takilan surucu programi `sure` sonunda kapatilir.
pub(crate) fn sureli_cikti(mut cmd: Command, sure: Duration) -> Option<String> {
    let mut surec = cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let mut boru = surec.stdout.take()?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut v = Vec::new();
        let _ = std::io::Read::read_to_end(&mut boru, &mut v);
        let _ = tx.send(v);
    });
    let v = rx.recv_timeout(sure).ok();
    if v.is_none() {
        let _ = surec.kill();
        // Surucu cagrisinda takilan surec hemen olmeyebilir; cagiran beklemesin.
        std::thread::spawn(move || surec.wait());
        return None;
    }
    let durum = surec.wait().ok()?;
    v.filter(|_| durum.success()).map(|v| String::from_utf8_lossy(&v).into_owned())
}

fn nvidia_smi_oku() -> Option<(String, u64, u64)> {
    let mut cmd = gizli_komut("nvidia-smi");
    cmd.args(["--query-gpu=name,memory.used,memory.total", "--format=csv,noheader,nounits"]);
    let text = sureli_cikti(cmd, SORGU_SURESI)?;
    parse_nvidia_smi_csv(&text)
}

fn ollama_yuklu_modeller(ollama_url: &str) -> Vec<(String, u64)> {
    let url = format!("{}/api/ps", ollama_base(ollama_url));
    let Ok(bayt) = crate::yerel_http::get_bytes(&url, Duration::from_secs(2)) else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(&bayt);
    parse_ollama_ps(&text)
}

fn embedding_modeli_mi(ad: &str) -> bool {
    let low = ad.to_ascii_lowercase();
    low.contains("embed")
        || low.contains("bge")
        || low.contains("minilm")
        || low.contains("e5-")
        || low.contains("mxbai")
}

pub(crate) fn model_bosalt(base: &str, model_ad: &str) -> bool {
    let body = json!({
        "model": model_ad,
        "keep_alive": 0
    });
    let timeout = Duration::from_secs(5);

    let gen_url = format!("{base}/api/generate");
    let gen_ok = crate::yerel_http::post_json(&gen_url, &body, timeout)
        .is_ok_and(|resp| resp.get("error").is_none());

    if embedding_modeli_mi(model_ad) || !gen_ok {
        let embed_url = format!("{base}/api/embed");
        let embed_ok = crate::yerel_http::post_json(&embed_url, &body, timeout)
            .is_ok_and(|resp| resp.get("error").is_none());
        return gen_ok || embed_ok;
    }

    true
}

fn turkce_sade(s: &str) -> String {
    s.trim()
        .chars()
        .map(|c| match c {
            'İ' | 'I' | 'ı' => 'i',
            'Ş' | 'ş' => 's',
            'Ğ' | 'ğ' => 'g',
            'Ü' | 'ü' => 'u',
            'Ö' | 'ö' => 'o',
            'Ç' | 'ç' => 'c',
            other => other.to_ascii_lowercase(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(windows)]
    fn takilan_sorgu_kapatilir() {
        let komut = |a: &[&str]| {
            let mut c = gizli_komut("ping");
            c.args(a);
            c
        };
        let bas = std::time::Instant::now();
        assert_eq!(sureli_cikti(komut(&["-n", "30", "127.0.0.1"]), Duration::from_millis(300)), None);
        assert!(bas.elapsed() < Duration::from_secs(5));
        assert!(sureli_cikti(komut(&["-n", "1", "127.0.0.1"]), Duration::from_secs(10)).is_some());
    }

    #[test]
    fn nvidia_smi_csv_tek_gpu_cozulur() {
        let csv = "NVIDIA GeForce RTX 4060 Laptop GPU, 4218, 8188\r\n";
        let got = parse_nvidia_smi_csv(csv);
        assert_eq!(
            got,
            Some(("NVIDIA GeForce RTX 4060 Laptop GPU".to_string(), 4218, 8188))
        );
    }

    #[test]
    fn nvidia_smi_csv_birimli_ve_coklu_satir_cozulur() {
        let csv = "\nNVIDIA GeForce RTX 4060, 1024 MiB, 8188 MiB\nIntel UHD, [N/A], [N/A]\n";
        let got = parse_nvidia_smi_csv(csv);
        assert_eq!(got, Some(("NVIDIA GeForce RTX 4060".to_string(), 1024, 8188)));
    }

    #[test]
    fn nvidia_smi_csv_gecersiz_girdi_none_doner() {
        assert_eq!(parse_nvidia_smi_csv(""), None);
        assert_eq!(parse_nvidia_smi_csv("NVIDIA GPU, [N/A], [N/A]"), None);
        assert_eq!(parse_nvidia_smi_csv("bozuk satir"), None);
    }

    #[test]
    fn ollama_ps_json_modeller_ve_vram_mb_cozulur() {
        let raw = r#"{
            "models": [
                {
                    "name": "qwen3:8b",
                    "model": "qwen3:8b",
                    "size": 5225388164,
                    "size_vram": 5225388164
                },
                {
                    "name": "nomic-embed-text:latest",
                    "model": "nomic-embed-text:latest",
                    "size": 274302450,
                    "size_vram": 274302450
                },
                {
                    "model": "cpu-only:latest",
                    "size_vram": 0
                }
            ]
        }"#;
        let got = parse_ollama_ps(raw);
        assert_eq!(
            got,
            vec![
                ("qwen3:8b".to_string(), 4983),
                ("nomic-embed-text:latest".to_string(), 262),
                ("cpu-only:latest".to_string(), 0),
            ]
        );
    }

    #[test]
    fn ollama_ps_bos_veya_bozuk_json_bos_vektor_doner() {
        assert!(parse_ollama_ps(r#"{"models":[]}"#).is_empty());
        assert!(parse_ollama_ps("not json").is_empty());
        assert!(parse_ollama_ps("{}").is_empty());
    }

    #[test]
    fn ollama_base_v1_ekini_temizler() {
        assert_eq!(ollama_base("http://127.0.0.1:11434/v1"), "http://127.0.0.1:11434");
        assert_eq!(ollama_base("http://127.0.0.1:11434/v1/"), "http://127.0.0.1:11434");
        assert_eq!(ollama_base("http://localhost:11434/"), "http://localhost:11434");
        assert_eq!(ollama_base("  "), "http://127.0.0.1:11434");
    }

    #[test]
    fn durum_ozet_bicimi_okunakli() {
        let d = GpuDurum {
            ad: "NVIDIA GeForce RTX 4060 Laptop GPU".into(),
            kullanilan_mb: 4094,
            toplam_mb: 8188,
            yuklu_modeller: vec![("qwen3:8b".into(), 3800)],
        };
        let ozet = durum_ozet(&d);
        assert!(ozet.contains("RTX 4060"));
        assert!(ozet.contains("4094 / 8188 MB (%50)"));
        assert!(ozet.contains("`qwen3:8b` (3800 MB)"));
        assert!(ozet.contains("/vram bosalt"));
    }

    #[test]
    fn komut_isle_gecersiz_arguman_kullanim_doner() {
        let s = komut_isle("http://127.0.0.1:11434/v1", "bilinmeyen");
        assert!(s.contains("/vram bosalt"));
    }
}
