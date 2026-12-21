//! Gorev gecmisi ve oynatma kaydi: `%LOCALAPPDATA%\Ajan\gecmis.jsonl`.
//! Son 200 kayit tutulur; hassas anahtar sozcukler maskelenir.
use ortak::Action;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const EN_COK_KAYIT: usize = 200;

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
        istek: temizle(istek, 200),
        sonuc: temizle(sonuc, 200),
        sure_ms: sure.as_millis() as u64,
        eylemler: eylemler.to_vec(),
    };
    let mut hepsi = yoldan_oku(yol);
    hepsi.push(k);
    if hepsi.len() > EN_COK_KAYIT {
        let at = hepsi.len() - EN_COK_KAYIT;
        hepsi.drain(..at);
    }
    if let Some(ust) = yol.parent() {
        let _ = std::fs::create_dir_all(ust);
    }
    let mut cikti = String::new();
    for x in &hepsi {
        if let Ok(s) = serde_json::to_string(x) {
            cikti.push_str(&s);
            cikti.push('\n');
        }
    }
    let _ = std::fs::write(yol, cikti);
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
    metin.lines().filter_map(|l| serde_json::from_str::<Kayit>(l).ok()).collect()
}

fn temizle(s: &str, sinir: usize) -> String {
    let tek = s.replace(['\r', '\n'], " ");
    let kucuk = tek.to_lowercase();
    if ["şifre", "sifre", "parola", "password", "api_key", "apikey", "sk-ant-", "aiza"]
        .iter()
        .any(|k| kucuk.contains(k))
    {
        return "[gizlendi]".into();
    }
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
}
