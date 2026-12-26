//! Gorev gecmisi ve oynatma kaydi: `%LOCALAPPDATA%\Ajan\gecmis.jsonl`.
//! Son 200 kayit tutulur; hassas anahtar sozcukler maskelenir.
use ortak::Action;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const EN_COK_KAYIT: usize = 200;
pub const GIZLI: &str = "[gizlendi]";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Kayit {
    pub t: u64,
    pub tur: String,
    pub istek: String,
    pub sonuc: String,
    pub sure_ms: u64,
    #[serde(default)]
    pub eylemler: Vec<Action>,
}

impl Kayit {
    /// Adimlar oldugu gibi yeniden oynatilabilir mi. Oge numarasi yalniz o anki bakista gecerlidir.
    pub fn tekrarlanabilir(&self) -> bool {
        !self.eylemler.is_empty() && !self.numarali()
    }

    fn numarali(&self) -> bool {
        self.eylemler.iter().any(|a| matches!(a, Action::ClickElement { .. } | Action::SetText { .. }))
    }

    /// Kayit neden tekrarlanamaz; `None` ise tekrarlanabilir. Eski surumun kayitlari icin de gecerlidir.
    pub fn tekrar_engeli(&self) -> Option<&'static str> {
        if self.numarali() {
            Some("ekrandaki öğe numarasına bağlı; ekran değişince numaralar kayar. İsteği yeniden yaz")
        } else if self.eylemler.is_empty() && self.istek == GIZLI {
            Some("gizlendi")
        } else {
            None
        }
    }

    /// Istek metni tek basina anlamli mi: "5'e tıkla" degil, "Kaydet'e tıkla" evet.
    pub fn metni_yeterli(&self) -> bool {
        !self.numarali() || matches!(komut::Parser::new().parse(&self.istek, 0), komut::Parsed::ClickNamed(_))
    }
}

pub fn yol() -> Option<PathBuf> {
    crate::veri_klasoru_yolu().map(|d| d.join("Ajan").join("gecmis.jsonl"))
}

pub fn kaydet(tur: &str, istek: &str, sonuc: &str, sure: Duration, eylemler: &[Action]) {
    let Some(p) = yol() else { return };
    kaydet_yola(&p, tur, istek, sonuc, sure, eylemler);
}

pub fn kaydet_yola(yol: &Path, tur: &str, istek: &str, sonuc: &str, sure: Duration, eylemler: &[Action]) {
    let t = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    let k = Kayit {
        t,
        tur: tur.to_string(),
        istek: if eylemler.iter().any(gizli_metin) { GIZLI.into() } else { temizle(istek, 200) },
        sonuc: temizle(sonuc, 200),
        sure_ms: sure.as_millis() as u64,
        // Gizlenen kaydin adimlari da metni tasir.
        eylemler: if eylemler.iter().any(gizli_metin) || gizli_mi(istek) { Vec::new() } else { eylemler.to_vec() },
    };
    let _k = crate::dosya::kilitle(yol);
    // Okunamayan dosyanin ustune yazilmaz.
    let mut hepsi = match std::fs::read_to_string(yol) {
        Ok(m) => {
            let v = coz(&m);
            // Cozulemeyen satirlar yeniden yazarken kaybolur; once kopyasi alinir.
            if v.len() < m.lines().filter(|s| !s.trim().is_empty()).count() && crate::dosya::bozugu_sakla(yol).is_err() {
                return;
            }
            v
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(_) => return,
    };
    hepsi.push(k);
    if hepsi.len() > EN_COK_KAYIT {
        let at = hepsi.len() - EN_COK_KAYIT;
        hepsi.drain(..at);
    }
    let mut cikti = String::new();
    for x in &hepsi {
        if let Ok(s) = serde_json::to_string(x) {
            cikti.push_str(&s);
            cikti.push('\n');
        }
    }
    let _ = crate::dosya::atomik_yaz(yol, cikti);
}

/// En yeni kayit bastan gelecek sekilde en cok `adet` kayit doner.
pub fn listele(adet: usize) -> Vec<Kayit> {
    let Some(p) = yol() else { return Vec::new() };
    yoldan_listele(&p, adet)
}

pub fn yoldan_listele(yol: &Path, adet: usize) -> Vec<Kayit> {
    let mut v = yoldan_oku(yol);
    v.reverse();
    v.truncate(adet);
    v
}

/// 1 tabanli sira numarasiyla (1 = en yeni) kayit getirir.
pub fn sec(no: usize) -> Option<Kayit> {
    if no == 0 {
        return None;
    }
    listele(no).into_iter().nth(no - 1)
}

fn yoldan_oku(yol: &Path) -> Vec<Kayit> {
    let Ok(metin) = std::fs::read_to_string(yol) else { return Vec::new() };
    coz(&metin)
}

fn coz(metin: &str) -> Vec<Kayit> {
    metin.lines().filter_map(|l| serde_json::from_str::<Kayit>(l).ok()).collect()
}

/// Yazdirilan metin parola ya da anahtar gibi mi.
fn gizli_metin(a: &Action) -> bool {
    match a {
        Action::Type { text } | Action::SetText { text, .. } => gizli_mi(text) || crate::panolar::sifre_benzeri_mi(text),
        _ => false,
    }
}

pub(crate) fn gizli_mi(s: &str) -> bool {
    let kucuk = guvenlik::fold(s);
    let anahtar = |k: &str| {
        let k = k.trim_matches(|c: char| "\"'`“”‘’()[]{},;.".contains(c));
        // "token:sk-..." ve "sifre=..."; adresler bolunmez.
        crate::panolar::sifre_benzeri_mi(k) || !k.contains("://") && k.split([':', '=']).skip(1).any(crate::panolar::sifre_benzeri_mi)
    };
    ["sifre", "parola", "password", "api_key", "apikey", "sk-ant-", "aiza"].iter().any(|k| kucuk.contains(k))
        || s.split_whitespace().any(anahtar)
}

fn temizle(s: &str, sinir: usize) -> String {
    if gizli_mi(s) {
        return GIZLI.into();
    }
    let tek = s.replace(['\r', '\n'], " ");
    let mut out: String = tek.trim().chars().take(sinir).collect();
    if tek.trim().chars().count() > sinir {
        out.push('…');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gizli_sozler_yakalanir() {
        for m in ["ŞİFREM 12345 yaz", "SİFRE 12345", "\"ghp_1234567890abcdef\" yaz", "token:sk-abc123456DEF789 yaz"] {
            assert!(gizli_mi(m), "{m}");
        }
        assert!(!gizli_mi("https://www.youtube.com/watch?v=dQw4w9WgXcQ aç") && !gizli_mi("saat 10:30 toplantı"));
    }

    #[test]
    fn kaydet_listele_ve_gizle() {
        let p = std::env::temp_dir().join(format!("ajan-gecmis-test-{}.jsonl", std::process::id()));
        let _ = std::fs::remove_file(&p);
        kaydet_yola(&p, "aninda", "aşağı kaydır", "Tamam.", Duration::from_millis(45), &[]);
        kaydet_yola(&p, "model", "şifrem 12345 yaz", "Tamam.", Duration::from_millis(800), &[]);
        let l = yoldan_listele(&p, 10);
        let _ = std::fs::remove_file(&p);
        assert_eq!(l.len(), 2);
        assert_eq!(l[0].istek, "[gizlendi]");
        assert_eq!(l[1].istek, "aşağı kaydır");
        assert_eq!(l[1].sure_ms, 45);
    }

    #[test]
    fn bozuk_satir_kopyalanmadan_silinmez() {
        let d = std::env::temp_dir().join(format!("ajan-gecmis-bozuk-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let (y, kopya) = (d.join("g.jsonl"), d.join("g.jsonl.bozuk"));
        kaydet_yola(&y, "model", "ilk", "Tamam.", Duration::ZERO, &[]);
        kaydet_yola(&y, "model", "ikinci", "Tamam.", Duration::ZERO, &[]);
        assert!(!kopya.exists(), "saglam dosya kopyalanmaz");
        let bozuk = format!("{}{{yarim\n", std::fs::read_to_string(&y).unwrap());
        std::fs::write(&y, &bozuk).unwrap();
        kaydet_yola(&y, "model", "ucuncu", "Tamam.", Duration::ZERO, &[]);
        assert_eq!(std::fs::read_to_string(&kopya).unwrap(), bozuk);
        assert_eq!(yoldan_listele(&y, 9).len(), 3);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn numaraya_bagli_kayit_tekrarlanmaz() {
        // Diskteki eski kayit bicimi.
        let oku = |istek: &str, eylemler: &str| -> Kayit {
            serde_json::from_str(&format!(
                r#"{{"t":1,"tur":"aninda","istek":"{istek}","sonuc":"Tamam.","sure_ms":5,"eylemler":{eylemler}}}"#
            ))
            .unwrap()
        };
        let adim = |a: Action| serde_json::to_string(&[Action::Wait { ms: 1 }, a]).unwrap();
        let tikla = adim(Action::ClickElement { no: 5, button: ortak::Button::Left, count: 1 });
        let yaz = adim(Action::SetText { no: 3, text: "a".into() });
        for (istek, a, metin) in [("5'e tıkla", &tikla, false), ("Kaydet'e tıkla", &tikla, true), ("3'e a yaz", &yaz, false)] {
            let k = oku(istek, a);
            assert!(!k.tekrarlanabilir(), "{istek}");
            assert!(k.tekrar_engeli().unwrap().contains("numara"), "{istek}");
            assert_eq!(k.metni_yeterli(), metin, "{istek}");
        }
        let k = oku("aşağı kaydır", &adim(Action::Scroll { dx: 0, dy: 3, at: None }));
        assert!(k.tekrarlanabilir() && k.tekrar_engeli().is_none() && k.metni_yeterli());
        // Adimsiz kayit istek metniyle yeniden yurutulur.
        let k = oku("hava nasıl", "[]");
        assert!(!k.tekrarlanabilir() && k.tekrar_engeli().is_none() && k.metni_yeterli());
        assert_eq!(oku(GIZLI, "[]").tekrar_engeli(), Some("gizlendi"));
    }

    #[test]
    fn yazdirilan_parola_adimlarda_da_kalmaz() {
        let p = std::env::temp_dir().join(format!("ajan-gecmis-gizli-{}.jsonl", std::process::id()));
        let _ = std::fs::remove_file(&p);
        let yaz = |m: &str| vec![Action::Type { text: m.into() }];
        kaydet_yola(&p, "aninda", "P@ssw0rd!2026 yaz", "Tamam.", Duration::ZERO, &yaz("P@ssw0rd!2026"));
        kaydet_yola(&p, "aninda", "merhaba yaz", "Tamam.", Duration::ZERO, &yaz("merhaba"));
        let ham = std::fs::read_to_string(&p).unwrap();
        let l = yoldan_listele(&p, 10);
        let _ = std::fs::remove_file(&p);
        assert!(!ham.contains("P@ssw0rd"), "{ham}");
        assert_eq!((l[1].istek.as_str(), l[1].eylemler.len()), (GIZLI, 0));
        assert_eq!((l[0].istek.as_str(), l[0].eylemler.len()), ("merhaba yaz", 1));
    }
}
