//! Uygulamaya göre akıllı hızlı çipler (Context-Aware Smart Quick Chips).
//!
//! Ön plandaki uygulamanın adına veya çalıştırılabilir dosya adına göre
//! komut çubuğunda gösterilecek bağlamsal hızlı eylem çiplerini üretir.

/// Komut çubuğunda tek bir hızlı eylem çipini temsil eder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cip {
    /// Kullanıcıya gösterilen kısa Türkçe etiket.
    pub etiket: &'static str,
    /// Çipe tıklandığında gönderilecek veya giriş alanına yazılacak komut.
    pub komut: &'static str,
}

const TARAYICI_CIPLERI: &[Cip] = &[
    Cip {
        etiket: "Sayfayı özetle",
        komut: "/gor Bu sayfayı kısaca özetle",
    },
    Cip {
        etiket: "Sekmeleri listele",
        komut: "/sekmeler",
    },
    Cip {
        etiket: "Ekranda ne var?",
        komut: "/gor",
    },
    Cip {
        etiket: "Metni oku",
        komut: "/oku",
    },
];

const GELISTIRME_CIPLERI: &[Cip] = &[
    Cip {
        etiket: "Hatayı incele",
        komut: "/gor Ekrandaki kod veya hatayı kısaca açıkla",
    },
    Cip {
        etiket: "Ekranı oku",
        komut: "/oku",
    },
    Cip {
        etiket: "Dosya ara",
        komut: "/ara ",
    },
    Cip {
        etiket: "Pano özetle",
        komut: "/pano",
    },
];

const BELGE_CIPLERI: &[Cip] = &[
    Cip {
        etiket: "Önemli noktalar",
        komut: "/gor Bu belgedeki en önemli noktaları maddelerle özetle",
    },
    Cip {
        etiket: "Sınav sorusu çıkar",
        komut: "/gor Bu sayfadan 3 olası sınav sorusu çıkar",
    },
    Cip {
        etiket: "Metni oku",
        komut: "/oku",
    },
    Cip {
        etiket: "Not al",
        komut: "/not ",
    },
];

const MESAJLASMA_CIPLERI: &[Cip] = &[
    Cip {
        etiket: "Kibar yanıt taslağı",
        komut: "/gor Son mesaja kısa ve kibar bir Türkçe yanıt taslağı yaz",
    },
    Cip {
        etiket: "Mesajı özetle",
        komut: "/oku",
    },
    Cip {
        etiket: "Not al",
        komut: "/not ",
    },
];

const CAD_CIPLERI: &[Cip] = &[
    Cip {
        etiket: "Ekrandaki parçayı incele",
        komut: "/gor",
    },
    Cip {
        etiket: "VRAM boşalt",
        komut: "/vram bosalt",
    },
    Cip {
        etiket: "Not al",
        komut: "/not ",
    },
];

const VARSAYILAN_CIPLER: &[Cip] = &[
    Cip {
        etiket: "Ekranda ne var?",
        komut: "/gor",
    },
    Cip {
        etiket: "Ekranı oku",
        komut: "/oku",
    },
    Cip {
        etiket: "Dosya ara",
        komut: "/ara ",
    },
    Cip {
        etiket: "VRAM durumu",
        komut: "/vram",
    },
];

/// Küçük harfe çevrilmiş metinde alfasayısal sınırlarla ayrılmış tam sözcük/parça arar.
fn has_token(lower: &str, target: &str) -> bool {
    lower
        .split(|c: char| !c.is_alphanumeric())
        .any(|tok| tok == target)
}

fn any_contains(lower: &str, patterns: &[&str]) -> bool {
    patterns.iter().any(|p| lower.contains(p))
}

fn any_token(lower: &str, tokens: &[&str]) -> bool {
    tokens.iter().any(|t| has_token(lower, t))
}

/// Ön plandaki uygulama adına veya çalıştırılabilir dosya adına göre
/// (büyük/küçük harf duyarsız) uygun hızlı çip dilimini döndürür.
pub fn cipler_icin(uygulama: &str) -> &'static [Cip] {
    let lower = uygulama.to_ascii_lowercase();
    if lower.trim().is_empty() {
        return VARSAYILAN_CIPLER;
    }

    // CAD / 3D tasarım uygulamaları
    if any_contains(&lower, &["solidworks", "sldworks", "blender", "autocad"])
        || any_token(&lower, &["acad"])
    {
        return CAD_CIPLERI;
    }

    // Mesajlaşma uygulamaları
    if any_contains(&lower, &["whatsapp", "telegram", "discord"])
        || any_token(&lower, &["slack"])
    {
        return MESAJLASMA_CIPLERI;
    }

    // Belge / PDF / Ofis uygulamaları
    if any_contains(
        &lower,
        &[
            "acrobat",
            "acrord",
            "foxit",
            "sumatra",
            "winword",
            "powerpoint",
            "powerpnt",
        ],
    ) || any_token(&lower, &["pdf", "word"])
    {
        return BELGE_CIPLERI;
    }

    // Kod editörleri, IDE'ler ve uçbirimler
    if any_contains(
        &lower,
        &[
            "vscode",
            "vs code",
            "visual studio code",
            "codeblocks",
            "code::blocks",
            "intellij",
            "idea64",
            "terminal",
            "powershell",
            "pwsh",
        ],
    ) || any_token(&lower, &["code", "cursor", "idea", "wt"])
    {
        return GELISTIRME_CIPLERI;
    }

    // Web tarayıcıları
    if any_contains(&lower, &["chrome", "msedge", "firefox"])
        || any_token(&lower, &["edge", "brave", "opera"])
    {
        return TARAYICI_CIPLERI;
    }

    VARSAYILAN_CIPLER
}

/// Seçilen uygulamanın hızlı çiplerini `[{"etiket": "...", "komut": "..."}, ...]`
/// biçiminde geçerli JSON dizisi olarak döndürür.
pub fn cipler_json(uygulama: &str) -> String {
    let items: Vec<serde_json::Value> = cipler_icin(uygulama)
        .iter()
        .map(|c| {
            serde_json::json!({
                "etiket": c.etiket,
                "komut": c.komut,
            })
        })
        .collect();
    serde_json::Value::Array(items).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tarayici_eslesmesi() {
        for app in [
            "Google Chrome",
            "chrome.exe",
            "Microsoft Edge",
            "msedge.exe",
            "Mozilla Firefox",
            "Brave",
            "Opera.exe",
        ] {
            let cipler = cipler_icin(app);
            assert_eq!(cipler.len(), 4, "uygulama: {app}");
            assert_eq!(cipler[0].etiket, "Sayfayı özetle");
            assert_eq!(cipler[1].komut, "/sekmeler");
            assert_eq!(cipler[2].komut, "/gor");
            assert_eq!(cipler[3].komut, "/oku");
        }
    }

    #[test]
    fn gelistirme_ve_terminal_eslesmesi() {
        for app in [
            "Visual Studio Code",
            "Code.exe",
            "VS Code",
            "CodeBlocks",
            "Code::Blocks",
            "Cursor.exe",
            "IntelliJ IDEA",
            "idea64.exe",
            "Windows Terminal",
            "PowerShell",
            "pwsh.exe",
        ] {
            let cipler = cipler_icin(app);
            assert_eq!(cipler.len(), 4, "uygulama: {app}");
            assert_eq!(cipler[0].etiket, "Hatayı incele");
            assert_eq!(
                cipler[0].komut,
                "/gor Ekrandaki kod veya hatayı kısaca açıkla"
            );
            assert_eq!(cipler[1].komut, "/oku");
            assert_eq!(cipler[2].komut, "/ara ");
            assert_eq!(cipler[3].komut, "/pano");
        }
    }

    #[test]
    fn belge_ve_pdf_eslesmesi() {
        for app in [
            "Adobe Acrobat",
            "FoxitPDFReader.exe",
            "SumatraPDF.exe",
            "Ders_Notlari.pdf",
            "Microsoft Word",
            "WINWORD.EXE",
            "PowerPoint",
            "POWERPNT.EXE",
        ] {
            let cipler = cipler_icin(app);
            assert_eq!(cipler.len(), 4, "uygulama: {app}");
            assert_eq!(cipler[0].etiket, "Önemli noktalar");
            assert_eq!(
                cipler[1].komut,
                "/gor Bu sayfadan 3 olası sınav sorusu çıkar"
            );
            assert_eq!(cipler[2].komut, "/oku");
            assert_eq!(cipler[3].komut, "/not ");
        }
    }

    #[test]
    fn mesajlasma_eslesmesi() {
        for app in ["WhatsApp", "Telegram.exe", "Discord", "Slack"] {
            let cipler = cipler_icin(app);
            assert_eq!(cipler.len(), 3, "uygulama: {app}");
            assert_eq!(cipler[0].etiket, "Kibar yanıt taslağı");
            assert_eq!(
                cipler[0].komut,
                "/gor Son mesaja kısa ve kibar bir Türkçe yanıt taslağı yaz"
            );
            assert_eq!(cipler[1].komut, "/oku");
            assert_eq!(cipler[2].komut, "/not ");
        }
    }

    #[test]
    fn cad_ve_3d_eslesmesi() {
        for app in ["SOLIDWORKS 2024", "SLDWORKS.exe", "Blender", "AutoCAD 2025"] {
            let cipler = cipler_icin(app);
            assert_eq!(cipler.len(), 3, "uygulama: {app}");
            assert_eq!(cipler[0].etiket, "Ekrandaki parçayı incele");
            assert_eq!(cipler[0].komut, "/gor");
            assert_eq!(cipler[1].komut, "/vram bosalt");
            assert_eq!(cipler[2].komut, "/not ");
        }
    }

    #[test]
    fn varsayilan_geri_donus() {
        for app in ["", "   ", "Not Defteri", "Explorer.exe", "Hesap Makinesi"] {
            let cipler = cipler_icin(app);
            assert_eq!(cipler.len(), 4, "uygulama: {app}");
            assert_eq!(cipler[0].komut, "/gor");
            assert_eq!(cipler[1].komut, "/oku");
            assert_eq!(cipler[2].komut, "/ara ");
            assert_eq!(cipler[3].komut, "/vram");
        }
    }

    #[test]
    fn cipler_json_gecerli_cikti_uretir() {
        let raw = cipler_json("VS Code");
        let parsed: serde_json::Value =
            serde_json::from_str(&raw).expect("cipler_json geçerli JSON üretmeli");
        let arr = parsed.as_array().expect("kök değer JSON dizisi olmalı");
        assert_eq!(arr.len(), 4);
        assert_eq!(arr[0]["etiket"], "Hatayı incele");
        assert_eq!(
            arr[0]["komut"],
            "/gor Ekrandaki kod veya hatayı kısaca açıkla"
        );
        assert_eq!(arr[3]["etiket"], "Pano özetle");
        assert_eq!(arr[3]["komut"], "/pano");

        let fallback_raw = cipler_json("BilinmeyenUygulama");
        let fallback: serde_json::Value =
            serde_json::from_str(&fallback_raw).expect("varsayılan JSON geçerli olmalı");
        assert_eq!(fallback.as_array().unwrap().len(), 4);
    }
}
