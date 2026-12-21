//! Yerel semantik dosya ve not arama:
//! Ollama CUDA GPU (nomic-embed-text vb.) calisiyorsa L2-normalize edilmis gercek vektor (embedding) nokta carpimi kullanir;
//! Ollama kapaliysa Turkce katlamali kelime + 3-gram benzerligi ile aninda cevrimdisi arama yapar.
use crate::ayarlar::Ayarlar;
use flate2::read::ZlibDecoder;
use guvenlik::fold;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, UNIX_EPOCH};

const EN_COK_DOSYA: usize = 800;
const EN_BUYUK_DOSYA: u64 = 2 * 1024 * 1024;
const EN_COK_METIN: usize = 4_000;
const EN_COK_OKUMA_ISPARCACIGI: usize = 6;
const IKILI_SIHIR: &[u8; 5] = b"AJIX\x01";
const ATLA_KLASOR: &[&str] = &[
    ".git", ".obsidian", ".venv", "node_modules", "target", "target-ses", "target-yeni",
    "__pycache__", "AppData", ".cache", "dist", "build", "kurulu",
];
const UZANTILAR: &[&str] = &[
    "md", "txt", "rs", "py", "c", "cpp", "h", "hpp", "js", "ts", "json", "toml", "yaml", "yml",
    "csv", "html", "css", "tex", "pdf",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Kayit {
    yol: String,
    degisim: u64,
    ozet: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    vektor: Vec<f32>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Indeks {
    embed_model: String,
    kayitlar: Vec<Kayit>,
}

#[derive(Debug, Clone)]
pub struct Eslesme {
    pub yol: String,
    pub skor: f32,
    pub parca: String,
    pub semantik: bool,
}

static INDEKS_ONBELLEK: Mutex<Option<(PathBuf, u64, u64, Arc<Indeks>)>> = Mutex::new(None);

fn indeks_yolu() -> Option<PathBuf> {
    crate::veri_klasoru_yolu().map(|d| d.join("Ajan").join("hafiza_indeks.bin"))
}

fn eski_json_yolu(bin_yol: &Path) -> PathBuf {
    bin_yol.with_extension("json")
}

pub fn varsayilan_klasorler() -> Vec<PathBuf> {
    let mut liste = Vec::new();
    if let Some(profil) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) {
        let p = PathBuf::from(profil);
        for alt in [
            "Desktop",
            "Documents",
            "Downloads",
            r"OneDrive\Masaüstü",
            r"OneDrive\Desktop",
            r"OneDrive\Belgeler",
            r"OneDrive\Documents",
        ] {
            let k = p.join(alt);
            if k.is_dir() && !liste.contains(&k) {
                liste.push(k);
            }
        }
    }
    if let Some(not_kok) = std::env::var_os("AJAN_NOT_KLASORU").map(PathBuf::from) {
        if not_kok.is_dir() && !liste.contains(&not_kok) {
            liste.push(not_kok);
        }
    }
    liste
}

fn taranacak_klasorler(ayar: &Ayarlar) -> Vec<PathBuf> {
    if !ayar.arama_klasorleri.is_empty() {
        let ozel: Vec<PathBuf> = ayar
            .arama_klasorleri
            .iter()
            .map(PathBuf::from)
            .filter(|p| p.is_dir())
            .collect();
        if !ozel.is_empty() {
            return ozel;
        }
    }
    varsayilan_klasorler()
}

/// Yapilandirilmis klasorleri tarar, Ollama aciksa yerel GPU uzerinde embedding uretir.
pub fn indeksle(ayar: &Ayarlar) -> Result<String, String> {
    let yol = indeks_yolu().ok_or("LOCALAPPDATA bulunamadı")?;
    let mut onceki: HashMap<String, Kayit> = yukle_indeks(&yol)
        .kayitlar
        .into_iter()
        .map(|k| (k.yol.clone(), k))
        .collect();

    let mut dosyalar = Vec::new();
    for kok in taranacak_klasorler(ayar) {
        tara(&kok, 0, &mut dosyalar);
        if dosyalar.len() >= EN_COK_DOSYA {
            break;
        }
    }

    let gpu_var = crate::api::ollama_hazir(&ayar.ollama_url);
    let mut yeni = Vec::with_capacity(dosyalar.len());
    let mut okunacaklar: Vec<(PathBuf, String, u64)> = Vec::new();
    let mut bekleyen: Vec<usize> = Vec::new();
    let mut vektorlu = 0usize;

    for dosya in dosyalar {
        let anahtar = dosya.to_string_lossy().to_string();
        let degisim = std::fs::metadata(&dosya)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_secs());

        if let Some(eski) = onceki.remove(&anahtar) {
            if eski.degisim == degisim && (!gpu_var || !eski.vektor.is_empty()) {
                if !eski.vektor.is_empty() {
                    vektorlu += 1;
                }
                yeni.push(eski);
                continue;
            }
        }

        okunacaklar.push((dosya, anahtar, degisim));
    }

    // Yeni veya degismis dosyalari (PDF FlateDecode acma dahil) en fazla 6 is parcacigiyla paralel oku.
    if !okunacaklar.is_empty() {
        let is_sayisi = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4)
            .clamp(1, EN_COK_OKUMA_ISPARCACIGI)
            .min(okunacaklar.len());

        let okunanlar: Vec<Kayit> = if is_sayisi <= 1 {
            okunacaklar
                .iter()
                .filter_map(|(dosya, anahtar, degisim)| {
                    let ozet = dosya_metni(dosya)?;
                    Some(Kayit {
                        yol: anahtar.clone(),
                        degisim: *degisim,
                        ozet,
                        vektor: Vec::new(),
                    })
                })
                .collect()
        } else {
            let sira = AtomicUsize::new(0);
            let toplam_is = okunacaklar.len();
            let okunacak_ref = &okunacaklar;
            let sira_ref = &sira;

            std::thread::scope(|s| {
                let mut kollar = Vec::with_capacity(is_sayisi);
                for _ in 0..is_sayisi {
                    kollar.push(s.spawn(move || {
                        let mut yerel = Vec::new();
                        loop {
                            let idx = sira_ref.fetch_add(1, Ordering::Relaxed);
                            if idx >= toplam_is {
                                break;
                            }
                            let (ref dosya, ref anahtar, degisim) = okunacak_ref[idx];
                            if let Some(ozet) = dosya_metni(dosya) {
                                yerel.push(Kayit {
                                    yol: anahtar.clone(),
                                    degisim,
                                    ozet,
                                    vektor: Vec::new(),
                                });
                            }
                        }
                        yerel
                    }));
                }
                let mut birlesik = Vec::with_capacity(toplam_is);
                for kol in kollar {
                    if let Ok(yerel) = kol.join() {
                        birlesik.extend(yerel);
                    }
                }
                birlesik
            })
        };

        for kayit in okunanlar {
            let idx = yeni.len();
            yeni.push(kayit);
            if gpu_var {
                bekleyen.push(idx);
            }
        }
    }

    // Yerel GPU uzerinde 32'li toplu (batch) embedding — tek tek istekten ~25x hizli.
    if gpu_var && !bekleyen.is_empty() {
        for grup in bekleyen.chunks(32) {
            let metinler: Vec<&str> = grup.iter().map(|&i| yeni[i].ozet.as_str()).collect();
            if let Some(vektorler) = embed_toplu(&ayar.ollama_url, &ayar.ollama_embed_model, &metinler) {
                for (&i, mut v) in grup.iter().zip(vektorler) {
                    if !v.is_empty() {
                        l2_normalize(&mut v);
                        yeni[i].vektor = v;
                        vektorlu += 1;
                    }
                }
            }
        }
    }

    let toplam = yeni.len();
    let ind = Indeks { embed_model: ayar.ollama_embed_model.clone(), kayitlar: yeni };
    if let Some(ust) = yol.parent() {
        let _ = std::fs::create_dir_all(ust);
    }
    let veri = kodla_ikili(&ind);
    let veri_len = veri.len() as u64;
    std::fs::write(&yol, &veri).map_err(|e| format!("İndeks yazılamadı: {e}"))?;
    let (mtime, len) = dosya_meta(&yol).unwrap_or((0, veri_len));
    let mut onbellek = INDEKS_ONBELLEK.lock().unwrap_or_else(|e| e.into_inner());
    *onbellek = Some((yol, mtime, len, Arc::new(ind)));

    if vektorlu > 0 {
        Ok(format!("{toplam} dosya indekslendi ({vektorlu} tanesi yerel GPU vektörlü)."))
    } else {
        Ok(format!("{toplam} dosya indekslendi (hızlı yerel metin indeksi)."))
    }
}

/// Indekste dogal dil sorgusuyla en alakali dosyalari bulur. Indeks yoksa kendiliginden olusturur.
pub fn ara(ayar: &Ayarlar, sorgu: &str, adet: usize) -> Result<Vec<Eslesme>, String> {
    let sorgu = sorgu.trim();
    if sorgu.is_empty() {
        return Ok(Vec::new());
    }
    let yol = indeks_yolu().ok_or("LOCALAPPDATA bulunamadı")?;
    if !yol.exists() && !eski_json_yolu(&yol).exists() {
        let _ = indeksle(ayar);
    }
    let ind = yukle_indeks_onbellekli(&yol);
    if ind.kayitlar.is_empty() {
        return Ok(Vec::new());
    }

    let sorgu_vec = if ind.kayitlar.iter().any(|k| !k.vektor.is_empty()) && crate::api::ollama_hazir(&ayar.ollama_url) {
        embed_al(&ayar.ollama_url, &ayar.ollama_embed_model, sorgu).map(|mut v| {
            l2_normalize(&mut v);
            v
        })
    } else {
        None
    };

    let sorgu_kat = fold(sorgu);
    let sorgu_kelimeler: Vec<&str> = sorgu_kat.split_whitespace().filter(|w| w.len() >= 2).collect();
    let sorgu_gram = uclu_gramlar(&sorgu_kat);

    let mut sonuclar: Vec<Eslesme> = ind
        .kayitlar
        .iter()
        .filter_map(|k| {
            let ad = Path::new(&k.yol).file_name().and_then(|s| s.to_str()).unwrap_or(&k.yol);
            let ad_kat = fold(ad);
            let metin_kat = fold(&k.ozet);

            let mut metin_skor = 0.0f32;
            for w in &sorgu_kelimeler {
                if ad_kat.contains(w) {
                    metin_skor += 2.2;
                }
                if metin_kat.contains(w) {
                    metin_skor += 1.0;
                }
            }
            if !sorgu_kelimeler.is_empty() {
                metin_skor /= sorgu_kelimeler.len() as f32 * 2.5;
            }
            let gram_skor = jaccard(&sorgu_gram, &uclu_gramlar(&format!("{ad_kat} {metin_kat}")));
            let yerel_skor = (metin_skor * 0.75 + gram_skor * 0.25).min(1.0);

            let (skor, semantik) = match (&sorgu_vec, k.vektor.is_empty()) {
                (Some(sv), false) => {
                    let cos = nokta_carpim_8li(sv, &k.vektor).clamp(0.0, 1.0);
                    (cos * 0.65 + yerel_skor * 0.35, true)
                }
                _ => (yerel_skor, false),
            };

            if skor < 0.08 {
                return None;
            }
            Some(Eslesme {
                yol: k.yol.clone(),
                skor,
                parca: parca_sec(&k.ozet, &sorgu_kelimeler),
                semantik,
            })
        })
        .collect();

    sonuclar.sort_by(|a, b| b.skor.total_cmp(&a.skor));
    sonuclar.truncate(adet.max(1));
    Ok(sonuclar)
}

pub fn arama_ozeti(ayar: &Ayarlar, sorgu: &str) -> String {
    arama_sonuclari(ayar, sorgu).0
}

/// Hem kullaniciya gosterilecek ozeti hem de `/ac <no>` icin dosya yollarini doner.
pub fn arama_sonuclari(ayar: &Ayarlar, sorgu: &str) -> (String, Vec<String>) {
    match ara(ayar, sorgu, 5) {
        Err(e) => (format!("Arama hatası: {e}"), Vec::new()),
        Ok(l) if l.is_empty() => (
            format!("\"{sorgu}\" için eşleşen dosya bulunamadı. `/indeksle` ile indeksi yenileyebilirsin."),
            Vec::new(),
        ),
        Ok(l) => {
            let kip = if l[0].semantik { "GPU semantik" } else { "yerel" };
            let mut out = format!("**{}** ({kip} arama — {} sonuç):\n", sorgu.trim(), l.len());
            let mut yollar = Vec::with_capacity(l.len());
            for (i, e) in l.iter().enumerate() {
                let yuzde = (e.skor * 100.0).round().min(100.0) as u32;
                let ad = Path::new(&e.yol).file_name().and_then(|s| s.to_str()).unwrap_or(&e.yol);
                out.push_str(&format!("- **{}. {}** (%{yuzde}) — `{}`", i + 1, ad, e.yol));
                if !e.parca.is_empty() {
                    out.push_str(&format!("\n  {}", e.parca));
                }
                out.push('\n');
                yollar.push(e.yol.clone());
            }
            out.push_str("\nDosyayı açmak için: `/ac 1`");
            (out.trim_end().to_string(), yollar)
        }
    }
}

fn dosya_meta(yol: &Path) -> Option<(u64, u64)> {
    let meta = std::fs::metadata(yol).ok()?;
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs());
    Some((mtime, meta.len()))
}

fn yukle_indeks_onbellekli(yol: &Path) -> Arc<Indeks> {
    let aktif = if yol.exists() {
        yol.to_path_buf()
    } else {
        let eski = eski_json_yolu(yol);
        if eski.exists() { eski } else { yol.to_path_buf() }
    };
    let meta = dosya_meta(&aktif);
    if let Some((mtime, len)) = meta {
        let onbellek = INDEKS_ONBELLEK.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((ref p, m, l, ref arc)) = *onbellek {
            if p == &aktif && m == mtime && l == len {
                return Arc::clone(arc);
            }
        }
    }
    let ind = Arc::new(yukle_indeks(yol));
    if let Some((mtime, len)) = meta {
        let mut onbellek = INDEKS_ONBELLEK.lock().unwrap_or_else(|e| e.into_inner());
        *onbellek = Some((aktif, mtime, len, Arc::clone(&ind)));
    }
    ind
}

fn yukle_indeks(yol: &Path) -> Indeks {
    if let Ok(b) = std::fs::read(yol) {
        return coz_ikili(&b).unwrap_or_default();
    }
    let eski = eski_json_yolu(yol);
    if let Ok(b) = std::fs::read(&eski) {
        if let Ok(mut ind) = serde_json::from_slice::<Indeks>(&b) {
            for k in &mut ind.kayitlar {
                l2_normalize(&mut k.vektor);
            }
            return ind;
        }
    }
    Indeks::default()
}

fn yaz_str(buf: &mut Vec<u8>, s: &str) {
    let b = s.as_bytes();
    buf.extend_from_slice(&(b.len() as u32).to_le_bytes());
    buf.extend_from_slice(b);
}

fn kodla_ikili(ind: &Indeks) -> Vec<u8> {
    let tahmini = IKILI_SIHIR.len()
        + 4
        + ind.embed_model.len()
        + 4
        + ind
            .kayitlar
            .iter()
            .map(|k| 4 + k.yol.len() + 8 + 4 + k.ozet.len() + 4 + k.vektor.len() * 4)
            .sum::<usize>();
    let mut buf = Vec::with_capacity(tahmini);
    buf.extend_from_slice(IKILI_SIHIR);
    yaz_str(&mut buf, &ind.embed_model);
    buf.extend_from_slice(&(ind.kayitlar.len() as u32).to_le_bytes());
    for k in &ind.kayitlar {
        yaz_str(&mut buf, &k.yol);
        buf.extend_from_slice(&k.degisim.to_le_bytes());
        yaz_str(&mut buf, &k.ozet);
        buf.extend_from_slice(&(k.vektor.len() as u32).to_le_bytes());
        for &f in &k.vektor {
            buf.extend_from_slice(&f.to_le_bytes());
        }
    }
    buf
}

fn oku_u32(veri: &[u8], pos: &mut usize) -> Option<u32> {
    let son = pos.checked_add(4)?;
    let parca: [u8; 4] = veri.get(*pos..son)?.try_into().ok()?;
    *pos = son;
    Some(u32::from_le_bytes(parca))
}

fn oku_u64(veri: &[u8], pos: &mut usize) -> Option<u64> {
    let son = pos.checked_add(8)?;
    let parca: [u8; 8] = veri.get(*pos..son)?.try_into().ok()?;
    *pos = son;
    Some(u64::from_le_bytes(parca))
}

fn oku_str(veri: &[u8], pos: &mut usize) -> Option<String> {
    let len = oku_u32(veri, pos)? as usize;
    let son = pos.checked_add(len)?;
    let bayt = veri.get(*pos..son)?;
    *pos = son;
    std::str::from_utf8(bayt).ok().map(str::to_owned)
}

fn coz_ikili(veri: &[u8]) -> Option<Indeks> {
    if veri.len() < IKILI_SIHIR.len() || &veri[..IKILI_SIHIR.len()] != IKILI_SIHIR {
        return None;
    }
    let mut pos = IKILI_SIHIR.len();
    let embed_model = oku_str(veri, &mut pos)?;
    let adet = oku_u32(veri, &mut pos)? as usize;
    let max_olasi = veri.len().saturating_sub(pos) / 20;
    if adet > max_olasi {
        return None;
    }
    let mut kayitlar = Vec::with_capacity(adet);
    for _ in 0..adet {
        let yol = oku_str(veri, &mut pos)?;
        let degisim = oku_u64(veri, &mut pos)?;
        let ozet = oku_str(veri, &mut pos)?;
        let vlen = oku_u32(veri, &mut pos)? as usize;
        let vbayt_len = vlen.checked_mul(4)?;
        let vson = pos.checked_add(vbayt_len)?;
        let vbayt = veri.get(pos..vson)?;
        pos = vson;
        let mut vektor = Vec::with_capacity(vlen);
        for c in vbayt.chunks_exact(4) {
            vektor.push(f32::from_le_bytes([c[0], c[1], c[2], c[3]]));
        }
        kayitlar.push(Kayit { yol, degisim, ozet, vektor });
    }
    Some(Indeks { embed_model, kayitlar })
}

fn tara(klasor: &Path, derinlik: usize, cikti: &mut Vec<PathBuf>) {
    if derinlik > 4 || cikti.len() >= EN_COK_DOSYA {
        return;
    }
    let Ok(rd) = std::fs::read_dir(klasor) else { return };
    for entry in rd.flatten() {
        if cikti.len() >= EN_COK_DOSYA {
            break;
        }
        let yol = entry.path();
        let ad = entry.file_name();
        let ad_s = ad.to_string_lossy();
        if ad_s.starts_with('.') || ATLA_KLASOR.iter().any(|k| ad_s.eq_ignore_ascii_case(k)) {
            continue;
        }
        if yol.is_dir() {
            tara(&yol, derinlik + 1, cikti);
        } else if yol.is_file() {
            let uz = yol.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
            if UZANTILAR.contains(&uz.as_str()) {
                if std::fs::metadata(&yol).is_ok_and(|m| m.len() <= EN_BUYUK_DOSYA) {
                    cikti.push(yol);
                }
            }
        }
    }
}

fn dosya_metni(yol: &Path) -> Option<String> {
    let uz = yol.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
    let ad = yol.file_name().and_then(|s| s.to_str()).unwrap_or_default();
    if uz == "pdf" {
        let bayt = std::fs::read(yol).ok()?;
        let metin = pdf_okunur_metin(&bayt);
        return Some(format!("{ad}\n{metin}").chars().take(EN_COK_METIN).collect());
    }
    let icerik = std::fs::read_to_string(yol).ok()?;
    let temiz: String = icerik
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    Some(format!("{ad}\n{temiz}").chars().take(EN_COK_METIN).collect())
}

/// PDF icindeki sikistirilmis (FlateDecode) ve duz metin akislarindan okunabilir metin cikarir.
fn pdf_okunur_metin(bayt: &[u8]) -> String {
    let mut cikti = String::new();
    let mut pos = 0;
    let sinir = bayt.len().min(1024 * 1024);

    // 1) FlateDecode stream bloklarini ac ve icindeki (...) PDF metin dizgilerini topla.
    while pos + 6 < sinir && cikti.len() < EN_COK_METIN {
        let Some(rel) = bayt[pos..sinir].windows(6).position(|w| w == b"stream") else {
            break;
        };
        let mut s = pos + rel + 6;
        if s < sinir && bayt[s] == b'\r' {
            s += 1;
        }
        if s < sinir && bayt[s] == b'\n' {
            s += 1;
        }
        let Some(end_rel) = bayt[s..sinir].windows(9).position(|w| w == b"endstream") else {
            break;
        };
        let ham = &bayt[s..s + end_rel];
        let mut acilmis = Vec::new();
        let dec = ZlibDecoder::new(ham);
        if dec.take(64 * 1024).read_to_end(&mut acilmis).is_ok() && !acilmis.is_empty() {
            pdf_dizgi_topla(&acilmis, &mut cikti);
        } else {
            pdf_dizgi_topla(ham, &mut cikti);
        }
        pos = s + end_rel + 9;
    }

    if !cikti.is_empty() {
        return cikti;
    }

    // 2) Yedek: duz metin iceren PDF'lerden okunabilir parcalari topla.
    let mut akim = String::new();
    for &b in bayt.iter().take(256 * 1024) {
        if (0x20..=0x7E).contains(&b) {
            akim.push(b as char);
        } else {
            if akim.len() >= 6 && akim.chars().filter(|c| c.is_alphabetic()).count() >= 4 {
                if !cikti.is_empty() {
                    cikti.push(' ');
                }
                cikti.push_str(akim.trim());
                if cikti.len() >= EN_COK_METIN {
                    break;
                }
            }
            akim.clear();
        }
    }
    cikti
}

/// PDF icerik akisindaki `(metin)` literal dizgilerini cikarir.
fn pdf_dizgi_topla(veri: &[u8], cikti: &mut String) {
    let mut i = 0;
    while i < veri.len() && cikti.len() < EN_COK_METIN {
        if veri[i] != b'(' {
            i += 1;
            continue;
        }
        i += 1;
        let mut parca = String::new();
        let mut derin = 1u32;
        while i < veri.len() && derin > 0 {
            let b = veri[i];
            i += 1;
            if b == b'\\' && i < veri.len() {
                let n = veri[i];
                i += 1;
                match n {
                    b'n' | b'r' | b't' => parca.push(' '),
                    b'(' | b')' | b'\\' => parca.push(n as char),
                    _ => {}
                }
            } else if b == b'(' {
                derin += 1;
            } else if b == b')' {
                derin -= 1;
            } else if (0x20..=0x7E).contains(&b) || b >= 0xC0 {
                parca.push(b as char);
            }
        }
        let t = parca.trim();
        if t.len() >= 2 && t.chars().any(|c| c.is_alphabetic()) {
            if !cikti.is_empty() {
                cikti.push(' ');
            }
            cikti.push_str(t);
        }
    }
}

fn parca_sec(ozet: &str, kelimeler: &[&str]) -> String {
    let govde = ozet.split_once('\n').map_or(ozet, |(_, b)| b).trim();
    if govde.is_empty() {
        return String::new();
    }
    let kat = fold(govde);
    if let Some(w) = kelimeler.iter().find(|&&w| kat.contains(w)) {
        if let Some(pos) = kat.find(w) {
            let bas_char = kat[..pos].chars().count().saturating_sub(35);
            let s: String = govde.chars().skip(bas_char).take(110).collect();
            return format!("…{}…", s.trim());
        }
    }
    govde.chars().take(100).collect()
}

fn embed_al(ollama_url: &str, model: &str, metin: &str) -> Option<Vec<f32>> {
    embed_toplu(ollama_url, model, &[metin]).and_then(|mut v| v.pop())
}

fn embed_toplu(ollama_url: &str, model: &str, metinler: &[&str]) -> Option<Vec<Vec<f32>>> {
    let taban = ollama_url.trim_end_matches('/').trim_end_matches("/v1");
    let url = format!("{taban}/api/embed");
    let girdiler: Vec<String> = metinler.iter().map(|m| m.chars().take(1200).collect()).collect();
    let govde = json!({
        "model": model,
        "input": girdiler
    });
    let v = crate::yerel_http::post_json(&url, &govde, Duration::from_secs(45)).ok()?;
    let arr = v["embeddings"].as_array()?;
    let mut sonuc = Vec::with_capacity(arr.len());
    for item in arr {
        let vec: Vec<f32> = item
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|x| x.as_f64().map(|n| n as f32))
            .collect();
        sonuc.push(vec);
    }
    (!sonuc.is_empty()).then_some(sonuc)
}

/// Vektoru birim L2 uzunluguna normalize eder (norm ~= 0 ise degistirmez).
fn l2_normalize(v: &mut [f32]) {
    let mut kare_toplam = 0.0f32;
    for &x in v.iter() {
        kare_toplam += x * x;
    }
    let norm = kare_toplam.sqrt();
    if norm > 1e-8 {
        let ters = 1.0 / norm;
        for x in v.iter_mut() {
            *x *= ters;
        }
    }
}

/// L2-normalize edilmis iki vektor icin 8-genis acilimli (SIMD dostu) nokta carpim.
#[inline]
fn nokta_carpim_8li(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let (mut s0, mut s1, mut s2, mut s3) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    let (mut s4, mut s5, mut s6, mut s7) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);

    let a_chunks = a.chunks_exact(8);
    let b_chunks = b.chunks_exact(8);
    let a_rem = a_chunks.remainder();
    let b_rem = b_chunks.remainder();

    for (ca, cb) in a_chunks.zip(b_chunks) {
        s0 += ca[0] * cb[0];
        s1 += ca[1] * cb[1];
        s2 += ca[2] * cb[2];
        s3 += ca[3] * cb[3];
        s4 += ca[4] * cb[4];
        s5 += ca[5] * cb[5];
        s6 += ca[6] * cb[6];
        s7 += ca[7] * cb[7];
    }

    let mut toplam = ((s0 + s1) + (s2 + s3)) + ((s4 + s5) + (s6 + s7));
    for (&x, &y) in a_rem.iter().zip(b_rem) {
        toplam += x * y;
    }
    toplam
}

fn uclu_gramlar(s: &str) -> HashSet<String> {
    let ch: Vec<char> = s.chars().take(600).collect();
    ch.windows(3).map(|w| w.iter().collect()).collect()
}

fn jaccard(a: &HashSet<String>, b: &HashSet<String>) -> f32 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let kesisim = a.intersection(b).count() as f32;
    let birlesim = (a.len() + b.len()) as f32 - kesisim;
    if birlesim > 0.0 { kesisim / birlesim } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kosinus_ve_jaccard_calisir() {
        assert!((nokta_carpim_8li(&[1.0, 0.0], &[1.0, 0.0]) - 1.0).abs() < 1e-5);
        assert!(nokta_carpim_8li(&[1.0, 0.0], &[0.0, 1.0]).abs() < 1e-5);
        let a = uclu_gramlar("statik odev notlari");
        let b = uclu_gramlar("statik odev pdf");
        assert!(jaccard(&a, &b) > 0.35);
    }

    #[test]
    fn l2_normalize_ve_nokta_carpim_8li_dogru() {
        let mut v = vec![3.0f32, 4.0];
        l2_normalize(&mut v);
        assert!((v[0] - 0.6).abs() < 1e-5);
        assert!((v[1] - 0.8).abs() < 1e-5);
        assert!((nokta_carpim_8li(&v, &v) - 1.0).abs() < 1e-5);

        let mut sifir = vec![0.0f32; 10];
        l2_normalize(&mut sifir);
        assert!(sifir.iter().all(|&x| x == 0.0));
        assert_eq!(nokta_carpim_8li(&sifir, &sifir), 0.0);

        // 19 elemanli vektorlerle (2 x 8-li blok + 3 kalan) klasik kosinus ile karsilastir.
        let a_ham: Vec<f32> = (1..=19).map(|i| i as f32 * 0.5).collect();
        let b_ham: Vec<f32> = (1..=19).map(|i| ((i * 7) % 13) as f32 - 4.0).collect();
        let dot: f32 = a_ham.iter().zip(&b_ham).map(|(x, y)| x * y).sum();
        let na: f32 = a_ham.iter().map(|x| x * x).sum::<f32>().sqrt();
        let nb: f32 = b_ham.iter().map(|x| x * x).sum::<f32>().sqrt();
        let beklenen = dot / (na * nb);

        let mut a_norm = a_ham;
        let mut b_norm = b_ham;
        l2_normalize(&mut a_norm);
        l2_normalize(&mut b_norm);
        assert!((nokta_carpim_8li(&a_norm, &b_norm) - beklenen).abs() < 1e-5);
        assert!((nokta_carpim_8li(&a_norm, &a_norm) - 1.0).abs() < 1e-5);
        assert_eq!(nokta_carpim_8li(&a_norm, &[1.0, 2.0]), 0.0);
    }

    #[test]
    fn ikili_indeks_roundtrip_ve_json_yedek() {
        let orijinal = Indeks {
            embed_model: "nomic-embed-text".into(),
            kayitlar: vec![
                Kayit {
                    yol: r"C:\Notlar\proje_ozet.md".into(),
                    degisim: 1_735_000_123,
                    ozet: "Proje mimarisi ve performans özeti".into(),
                    vektor: (0..11).map(|i| i as f32 * 0.125 - 0.5).collect(),
                },
                Kayit {
                    yol: r"C:\Notlar\bos_vektor.txt".into(),
                    degisim: 42,
                    ozet: "Vektörsüz yerel kayıt".into(),
                    vektor: Vec::new(),
                },
            ],
        };

        let kodlu = kodla_ikili(&orijinal);
        assert!(kodlu.starts_with(b"AJIX\x01"));
        let cozulmus = coz_ikili(&kodlu).expect("ikili indeks çözülmeli");
        assert_eq!(cozulmus.embed_model, orijinal.embed_model);
        assert_eq!(cozulmus.kayitlar.len(), orijinal.kayitlar.len());
        for (a, b) in cozulmus.kayitlar.iter().zip(&orijinal.kayitlar) {
            assert_eq!(a.yol, b.yol);
            assert_eq!(a.degisim, b.degisim);
            assert_eq!(a.ozet, b.ozet);
            assert_eq!(a.vektor, b.vektor);
        }

        // Bozuk sihir veya kesilmis veri None donmeli.
        assert!(coz_ikili(b"BAD!").is_none());
        assert!(coz_ikili(&kodlu[..kodlu.len() - 3]).is_none());

        // .bin yokken eski .json yedegini okuyup vektorleri normalize etmeli.
        let dir = std::env::temp_dir().join(format!("ajan-hafiza-bin-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let bin_yol = dir.join("hafiza_indeks.bin");
        let json_yol = dir.join("hafiza_indeks.json");
        let eski = Indeks {
            embed_model: "nomic-embed-text".into(),
            kayitlar: vec![Kayit {
                yol: "eski.md".into(),
                degisim: 99,
                ozet: "eski özet".into(),
                vektor: vec![3.0, 4.0],
            }],
        };
        std::fs::write(&json_yol, serde_json::to_vec(&eski).unwrap()).unwrap();
        let yuklenen = yukle_indeks(&bin_yol);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(yuklenen.kayitlar.len(), 1);
        assert_eq!(yuklenen.kayitlar[0].yol, "eski.md");
        assert!((yuklenen.kayitlar[0].vektor[0] - 0.6).abs() < 1e-5);
        assert!((yuklenen.kayitlar[0].vektor[1] - 0.8).abs() < 1e-5);
    }

    #[test]
    fn dosya_arama_eslesir() {
        let dir = std::env::temp_dir().join(format!("ajan-hafiza-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("fizik_notlari.md"), "Klasik mekanik moment ve denge formülleri").unwrap();
        std::fs::write(dir.join("alisveris.txt"), "kahve süt ekmek").unwrap();

        let mut ayar = Ayarlar::default();
        ayar.arama_klasorleri = vec![dir.to_string_lossy().to_string()];
        ayar.ollama_url = "http://127.0.0.1:1".into(); // cevrimdisi yedek testi
        let ozet = indeksle(&ayar).unwrap();
        assert!(ozet.contains("2 dosya"), "{ozet}");
        let res = ara(&ayar, "mekanik moment", 3).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(!res.is_empty());
        assert!(res[0].yol.contains("fizik_notlari.md"));
    }
}
