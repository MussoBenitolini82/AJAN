//! Yerel semantik dosya ve not arama:
//! Ollama CUDA GPU (nomic-embed-text vb.) calisiyorsa L2-normalize edilmis gercek vektor (embedding) nokta carpimi kullanir;
//! Ollama kapaliysa Turkce katlamali kelime + 3-gram benzerligi ile aninda cevrimdisi arama yapar.
use crate::ayarlar::Ayarlar;
use flate2::read::ZlibDecoder;
use guvenlik::fold;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, UNIX_EPOCH};

const EN_COK_DOSYA: usize = 800;
const EN_BUYUK_DOSYA: u64 = 2 * 1024 * 1024;
const EN_COK_METIN: usize = 4_000;
/// Arama klasorunun altinda inilen en cok klasor sayisi.
const EN_DERIN_KLASOR: usize = 4;
const EN_COK_OKUMA_ISPARCACIGI: usize = 6;
const EMBED_TOPLU_BOYUT: usize = 16;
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

pub(crate) fn taranacak_klasorler(ayar: &Ayarlar) -> Vec<PathBuf> {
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
    let _k = crate::dosya::kilitle(&yol);
    let eski_indeks = yukle_indeks(&yol);
    // Baska modelin vektorleri yenisiyle karsilastirilamaz; metin kalir, vektor yeniden uretilir.
    let model_degisti = !eski_indeks.embed_model.is_empty() && eski_indeks.embed_model != ayar.ollama_embed_model;
    let mut onceki: HashMap<String, Kayit> = eski_indeks
        .kayitlar
        .into_iter()
        .map(|mut k| {
            if model_degisti {
                k.vektor.clear();
            }
            (k.yol.clone(), k)
        })
        .collect();

    let dosyalar = dosyalari_topla(&taranacak_klasorler(ayar));

    let gpu_var = crate::api::ollama_hazir(&ayar.ollama_url);
    let mut yeni = Vec::with_capacity(dosyalar.len());
    let mut okunacaklar: Vec<(PathBuf, String, u64)> = Vec::new();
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

        let mut okunanlar: Vec<Kayit> = if is_sayisi <= 1 {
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

        // Yerel GPU uzerinde EMBED_TOPLU_BOYUT'lu toplu (batch) embedding (basarisizsa tekil yedekli).
        if gpu_var {
            for grup in okunanlar.chunks_mut(EMBED_TOPLU_BOYUT) {
                let metinler: Vec<String> = grup.iter().map(|k| k.ozet.clone()).collect();
                if let Ok(vektorler) =
                    ollama_embed_batch(&ayar.ollama_url, &ayar.ollama_embed_model, &metinler)
                {
                    for (kayit, mut v) in grup.iter_mut().zip(vektorler) {
                        if !v.is_empty() {
                            l2_normalize(&mut v);
                            kayit.vektor = v;
                            vektorlu += 1;
                        }
                    }
                } else {
                    // Tek tek de olmadi: kalan bloklar da olmaz, dosya kilidi saatlerce tutulmasin.
                    break;
                }
            }
        }

        yeni.extend(okunanlar);
    }

    let toplam = yeni.len();
    let ind = Indeks { embed_model: ayar.ollama_embed_model.clone(), kayitlar: yeni };
    kaydet_indeks(&yol, ind)?;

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

    // Indeks baska modelle uretildiyse `/indeksle` yenileyene dek metin aramasi kullanilir.
    let model_ayni = ind.embed_model.is_empty() || ind.embed_model == ayar.ollama_embed_model;
    let sorgu_vec = if model_ayni && ind.kayitlar.iter().any(|k| !k.vektor.is_empty()) && crate::api::ollama_hazir(&ayar.ollama_url) {
        ollama_embed(&ayar.ollama_url, &ayar.ollama_embed_model, sorgu).map(|mut v| {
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

fn kaydet_indeks(yol: &Path, ind: Indeks) -> Result<(), String> {
    let veri = kodla_ikili(&ind);
    let veri_len = veri.len() as u64;
    crate::dosya::atomik_yaz(yol, &veri).map_err(|e| format!("İndeks yazılamadı: {e}"))?;
    let (mtime, len) = dosya_meta(yol).unwrap_or((0, veri_len));
    let mut onbellek = INDEKS_ONBELLEK.lock().unwrap_or_else(|e| e.into_inner());
    *onbellek = Some((yol.to_path_buf(), mtime, len, Arc::new(ind)));
    Ok(())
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

fn atlanacak_ad_mi(ad: &str) -> bool {
    ad.starts_with('.') || ATLA_KLASOR.iter().any(|k| ad.eq_ignore_ascii_case(k))
}

fn desteklenen_uzanti_mi(yol: &Path) -> bool {
    let uz = yol
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    UZANTILAR.contains(&uz.as_str())
}

/// Ic ice iki arama klasorunde ayni dosya bir kez alinir.
fn dosyalari_topla(klasorler: &[PathBuf]) -> Vec<PathBuf> {
    let mut dosyalar = Vec::new();
    let mut gorulen = HashSet::new();
    for kok in klasorler {
        let onceki = dosyalar.len();
        tara(kok, 0, &mut dosyalar);
        let yeni = dosyalar.split_off(onceki);
        dosyalar.extend(yeni.into_iter().filter(|y| {
            let ad = y.to_string_lossy();
            gorulen.insert(if cfg!(windows) { ad.to_lowercase() } else { ad.into_owned() })
        }));
        if dosyalar.len() >= EN_COK_DOSYA {
            break;
        }
    }
    dosyalar
}

fn tara(klasor: &Path, derinlik: usize, cikti: &mut Vec<PathBuf>) {
    if derinlik > EN_DERIN_KLASOR || cikti.len() >= EN_COK_DOSYA {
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
        if atlanacak_ad_mi(&ad_s) {
            continue;
        }
        if yol.is_dir() {
            tara(&yol, derinlik + 1, cikti);
        } else if yol.is_file() && desteklenen_uzanti_mi(&yol) {
            if std::fs::metadata(&yol).is_ok_and(|m| m.len() <= EN_BUYUK_DOSYA) {
                cikti.push(yol);
            }
        }
    }
}

fn dosya_metni(yol: &Path) -> Option<String> {
    let uz = yol.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
    let ad = yol.file_name().and_then(|s| s.to_str()).unwrap_or_default();
    if uz == "pdf" {
        let bayt = std::fs::read(yol).ok()?;
        let metin = match crate::calis::pdf::metin_cikar(&bayt, EN_COK_METIN) {
            Ok((m, _)) if crate::calis::pdf::okunakli(&m) => m.split_whitespace().collect::<Vec<_>>().join(" "),
            _ => pdf_okunur_metin(&bayt),
        };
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
        } else if !ham.iter().take(512).any(|b| *b < 0x20 && !b.is_ascii_whitespace()) {
            // Resim ve yazi tipi akisi metin degildir.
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

fn batch_embed_yaniti_coz(v: &Value, beklenen: usize) -> Option<Vec<Vec<f32>>> {
    let arr = v.get("embeddings")?.as_array()?;
    if arr.len() != beklenen {
        return None;
    }
    let mut sonuc = Vec::with_capacity(arr.len());
    for item in arr {
        let ic = item.as_array()?;
        if ic.is_empty() {
            return None;
        }
        let mut vec = Vec::with_capacity(ic.len());
        for x in ic {
            let n = x.as_f64()?;
            vec.push(n as f32);
        }
        sonuc.push(vec);
    }
    Some(sonuc)
}

fn ollama_embed(ollama_url: &str, model: &str, metin: &str) -> Option<Vec<f32>> {
    let taban = ollama_url.trim_end_matches('/').trim_end_matches("/v1");
    let url = format!("{taban}/api/embed");
    let girdi: String = metin.chars().take(1200).collect();
    let govde = json!({
        "model": model,
        "input": girdi
    });
    let v = crate::yerel_http::post_json(&url, &govde, Duration::from_secs(30)).ok()?;
    batch_embed_yaniti_coz(&v, 1).and_then(|mut vs| vs.pop())
}

fn ollama_embed_batch(
    ollama_url: &str,
    model: &str,
    metinler: &[String],
) -> Result<Vec<Vec<f32>>, String> {
    if metinler.is_empty() {
        return Ok(Vec::new());
    }
    let taban = ollama_url.trim_end_matches('/').trim_end_matches("/v1");
    let url = format!("{taban}/api/embed");
    let girdiler: Vec<String> = metinler.iter().map(|m| m.chars().take(1200).collect()).collect();
    let govde = json!({
        "model": model,
        "input": girdiler
    });
    let toplu_hata = match crate::yerel_http::post_json(&url, &govde, Duration::from_secs(60)) {
        Ok(v) => {
            if let Some(vektorler) = batch_embed_yaniti_coz(&v, metinler.len()) {
                return Ok(vektorler);
            }
            "Toplu embedding yanıtı beklenen biçimde değil".to_string()
        }
        Err(e) => e,
    };

    // Toplu istek basarisizsa veya sekli uymuyorsa tek tek ollama_embed ile devam et.
    let mut yedek = Vec::with_capacity(metinler.len());
    let mut basarili = false;
    for m in metinler {
        match ollama_embed(ollama_url, model, m) {
            Some(vec) => {
                basarili = true;
                yedek.push(vec);
            }
            None => yedek.push(Vec::new()),
        }
    }
    if basarili {
        Ok(yedek)
    } else {
        Err(toplu_hata)
    }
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

fn uclu_gramlar(s: &str) -> HashSet<[char; 3]> {
    let ch: Vec<char> = s.chars().take(600).collect();
    ch.windows(3).map(|w| [w[0], w[1], w[2]]).collect()
}

fn jaccard(a: &HashSet<[char; 3]>, b: &HashSet<[char; 3]>) -> f32 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let kesisim = a.intersection(b).count() as f32;
    let birlesim = (a.len() + b.len()) as f32 - kesisim;
    if birlesim > 0.0 { kesisim / birlesim } else { 0.0 }
}

/// Yapilandirilmis arama klasorlerini arka planda izleyip degisen dosyalari artimli indeksler.
pub struct DosyaIzleyici {
    dur: Arc<AtomicBool>,
}

impl DosyaIzleyici {
    pub fn baslat(ayar: Ayarlar) -> Self {
        let dur = Arc::new(AtomicBool::new(false));
        #[cfg(windows)]
        {
            let dur_klon = Arc::clone(&dur);
            let _ = std::thread::Builder::new()
                .name("hafiza-izleyici".into())
                .spawn(move || win_izleyici::izleyici_dongusu(ayar, dur_klon));
        }
        #[cfg(not(windows))]
        {
            let _ = ayar;
        }
        Self { dur }
    }
}

impl Drop for DosyaIzleyici {
    fn drop(&mut self) {
        self.dur.store(true, Ordering::SeqCst);
    }
}

#[cfg(any(windows, test))]
fn bildirim_kayitlarini_coz(veri: &[u8]) -> Vec<(u32, PathBuf)> {
    let mut yollar = Vec::new();
    let mut offset = 0usize;
    while offset + 12 <= veri.len() {
        let next_offset = u32::from_le_bytes([
            veri[offset],
            veri[offset + 1],
            veri[offset + 2],
            veri[offset + 3],
        ]) as usize;
        let eylem = u32::from_le_bytes([
            veri[offset + 4],
            veri[offset + 5],
            veri[offset + 6],
            veri[offset + 7],
        ]);
        let ad_bayt = u32::from_le_bytes([
            veri[offset + 8],
            veri[offset + 9],
            veri[offset + 10],
            veri[offset + 11],
        ]) as usize;

        let ad_bas = offset + 12;
        let Some(ad_son) = ad_bas.checked_add(ad_bayt) else {
            break;
        };
        if ad_son > veri.len() {
            break;
        }
        let utf16: Vec<u16> = veri[ad_bas..ad_son]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        let goreli = String::from_utf16_lossy(&utf16);
        if !goreli.is_empty() {
            yollar.push((eylem, PathBuf::from(goreli)));
        }

        if next_offset == 0 {
            break;
        }
        let Some(yeni_offset) = offset.checked_add(next_offset) else {
            break;
        };
        if yeni_offset <= offset || yeni_offset >= veri.len() {
            break;
        }
        offset = yeni_offset;
    }
    yollar
}

/// false: simdi islenemedi (Ollama kapali, indeks okunamiyor); degisiklikler saklanip yeniden denenmeli.
#[cfg(windows)]
fn artimli_guncelle(ayar: &Ayarlar, degisenler: &HashSet<PathBuf>) -> bool {
    indeks_yolu().is_none_or(|yol| artimli_yola(&yol, ayar, degisenler, crate::api::ollama_hazir(&ayar.ollama_url)))
}

#[cfg(windows)]
fn vektorlu_mu(ind: &Indeks) -> bool {
    ind.kayitlar.iter().any(|k| !k.vektor.is_empty())
}

#[cfg(windows)]
fn artimli_yola(yol: &Path, ayar: &Ayarlar, degisenler: &HashSet<PathBuf>, ollama: bool) -> bool {
    // Indeks hic kurulmadiysa ilk aramada bastan kurulur.
    if degisenler.is_empty() || !yol.exists() {
        return true;
    }
    let _k = crate::dosya::kilitle(yol);
    // Onbellege bakilmaz: baska surec az once yazmis olabilir. Bozuk indeksin ustune parca yazilmaz.
    let Some(mevcut) = std::fs::read(yol).ok().and_then(|b| coz_ikili(&b)) else { return false };
    // Vektorlu indeks Ollama'yi bekler; yalniz metin indeksi beklemeden guncellenir.
    if !ollama && vektorlu_mu(&mevcut) {
        return false;
    }
    let embed_model =
        if mevcut.embed_model.is_empty() { ayar.ollama_embed_model.clone() } else { mevcut.embed_model.clone() };
    let mut kayit_harita: HashMap<String, Kayit> = mevcut.kayitlar.into_iter().map(|k| (k.yol.clone(), k)).collect();
    let mut degisti = false;
    let mut okunanlar: Vec<Kayit> = Vec::new();

    for dosya in degisenler {
        let anahtar = dosya.to_string_lossy().to_string();
        let meta = match std::fs::metadata(dosya) {
            Ok(m) if m.is_file() && m.len() <= EN_BUYUK_DOSYA => m,
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => continue,
            _ => {
                degisti |= kayit_harita.remove(&anahtar).is_some();
                continue;
            }
        };
        let degisim =
            meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
        // Tam taramadaki dosya siniri burada da gecerli.
        if !kayit_harita.contains_key(&anahtar) && kayit_harita.len() + okunanlar.len() >= EN_COK_DOSYA {
            continue;
        }
        if let Some(ozet) = dosya_metni(dosya) {
            okunanlar.push(Kayit { yol: anahtar, degisim, ozet, vektor: Vec::new() });
        }
    }

    for grup in okunanlar.chunks_mut(EMBED_TOPLU_BOYUT).take_while(|_| ollama) {
        let metinler: Vec<String> = grup.iter().map(|k| k.ozet.clone()).collect();
        // Eski vektoru yeni metinle birakmak yaniltir; basarisizsa vektorsuz yazilir, `/indeksle` tamamlar.
        if let Ok(vektorler) = ollama_embed_batch(&ayar.ollama_url, &embed_model, &metinler) {
            for (kayit, mut v) in grup.iter_mut().zip(vektorler) {
                if !v.is_empty() {
                    l2_normalize(&mut v);
                    kayit.vektor = v;
                }
            }
        } else {
            break;
        }
    }
    for kayit in okunanlar {
        kayit_harita.insert(kayit.yol.clone(), kayit);
        degisti = true;
    }
    !degisti || kaydet_indeks(yol, Indeks { embed_model, kayitlar: kayit_harita.into_values().collect() }).is_ok()
}

/// Kacirilan bildirimlerden sonra: yalniz degisen dosyalar yeniden okunur.
#[cfg(windows)]
fn tam_guncelle(ayar: &Ayarlar) -> bool {
    match indeks_yolu() {
        Some(y) if y.exists() => (crate::api::ollama_hazir(&ayar.ollama_url) || !vektorlu_mu(&yukle_indeks(&y))) && indeksle(ayar).is_ok(),
        _ => true,
    }
}

#[cfg(windows)]
mod win_izleyici {
    use super::{
        artimli_guncelle, atlanacak_ad_mi, bildirim_kayitlarini_coz, desteklenen_uzanti_mi,
        tam_guncelle, taranacak_klasorler, EN_DERIN_KLASOR,
    };
    use crate::ayarlar::Ayarlar;
    use std::collections::HashSet;
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::path::{Component, Path, PathBuf};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    const INVALID_HANDLE_VALUE: *mut c_void = (-1isize) as *mut c_void;
    const FILE_LIST_DIRECTORY: u32 = 0x0001;
    const FILE_SHARE_READ: u32 = 0x0001;
    const FILE_SHARE_WRITE: u32 = 0x0002;
    const FILE_SHARE_DELETE: u32 = 0x0004;
    const OPEN_EXISTING: u32 = 3;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    const FILE_FLAG_OVERLAPPED: u32 = 0x4000_0000;
    const FILE_NOTIFY_CHANGE_FILE_NAME: u32 = 0x0000_0001;
    const FILE_NOTIFY_CHANGE_DIR_NAME: u32 = 0x0000_0002;
    const FILE_NOTIFY_CHANGE_LAST_WRITE: u32 = 0x0000_0010;
    const WAIT_TIMEOUT: u32 = 0x0000_0102;
    const THREAD_PRIORITY_BELOW_NORMAL: i32 = -1;
    const AZAMI_IZLENEN_KLASOR: usize = 64;
    const BEKLEME_MS: u32 = 500;
    const DEBOUNCE_SURE: Duration = Duration::from_secs(5);
    /// Ollama kapaliyken bekleyen degisiklikler bu aralikla yeniden denenir.
    const EN_GEC: Duration = Duration::from_secs(60);
    const YENIDEN_DENE: Duration = Duration::from_secs(60);
    /// Bundan cok degisiklik birikirse tek tek yerine klasorler yeniden taranir.
    const EN_COK_BEKLEYEN: usize = 500;
    const DEGISTI: u32 = 3;

    #[repr(C)]
    #[allow(dead_code)]
    struct Overlapped {
        internal: usize,
        internal_high: usize,
        offset: u32,
        offset_high: u32,
        h_event: *mut c_void,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateFileW(
            file_name: *const u16,
            desired_access: u32,
            share_mode: u32,
            security_attributes: *mut c_void,
            creation_disposition: u32,
            flags_and_attributes: u32,
            template_file: *mut c_void,
        ) -> *mut c_void;

        fn ReadDirectoryChangesW(
            directory: *mut c_void,
            buffer: *mut c_void,
            buffer_length: u32,
            watch_subtree: i32,
            notify_filter: u32,
            bytes_returned: *mut u32,
            overlapped: *mut Overlapped,
            completion_routine: *mut c_void,
        ) -> i32;

        fn GetOverlappedResult(
            file: *mut c_void,
            overlapped: *mut Overlapped,
            bytes_transferred: *mut u32,
            wait: i32,
        ) -> i32;

        fn CreateEventW(
            event_attributes: *mut c_void,
            manual_reset: i32,
            initial_state: i32,
            name: *const u16,
        ) -> *mut c_void;

        fn ResetEvent(event: *mut c_void) -> i32;

        fn WaitForMultipleObjects(
            count: u32,
            handles: *const *mut c_void,
            wait_all: i32,
            milliseconds: u32,
        ) -> u32;

        fn CancelIoEx(file: *mut c_void, overlapped: *mut Overlapped) -> i32;

        fn CloseHandle(object: *mut c_void) -> i32;

        fn GetCurrentThread() -> *mut c_void;

        fn SetThreadPriority(thread: *mut c_void, priority: i32) -> i32;
    }

    struct IzlenenKlasor {
        kok: PathBuf,
        dir_handle: *mut c_void,
        event_handle: *mut c_void,
        overlapped: Box<Overlapped>,
        buf: Box<[u32]>,
        beklemede: bool,
    }

    impl IzlenenKlasor {
        fn ac(kok: PathBuf) -> Option<Self> {
            let mut wide: Vec<u16> = kok.as_os_str().encode_wide().collect();
            wide.push(0);

            let dir_handle = unsafe {
                CreateFileW(
                    wide.as_ptr(),
                    FILE_LIST_DIRECTORY,
                    FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                    std::ptr::null_mut(),
                    OPEN_EXISTING,
                    FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED,
                    std::ptr::null_mut(),
                )
            };
            if dir_handle.is_null() || dir_handle == INVALID_HANDLE_VALUE {
                return None;
            }

            let event_handle = unsafe { CreateEventW(std::ptr::null_mut(), 1, 0, std::ptr::null()) };
            if event_handle.is_null() {
                unsafe {
                    let _ = CloseHandle(dir_handle);
                }
                return None;
            }

            let mut izlenen = Self {
                kok,
                dir_handle,
                event_handle,
                overlapped: Box::new(Overlapped {
                    internal: 0,
                    internal_high: 0,
                    offset: 0,
                    offset_high: 0,
                    h_event: event_handle,
                }),
                buf: vec![0u32; 2048].into_boxed_slice(),
                beklemede: false,
            };

            if !izlenen.dinlemeyi_baslat() {
                return None;
            }
            Some(izlenen)
        }

        fn dinlemeyi_baslat(&mut self) -> bool {
            unsafe {
                let _ = ResetEvent(self.event_handle);
                self.overlapped.internal = 0;
                self.overlapped.internal_high = 0;
                self.overlapped.offset = 0;
                self.overlapped.offset_high = 0;
                self.overlapped.h_event = self.event_handle;

                let ok = ReadDirectoryChangesW(
                    self.dir_handle,
                    self.buf.as_mut_ptr() as *mut c_void,
                    (self.buf.len() * std::mem::size_of::<u32>()) as u32,
                    1,
                    FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE,
                    std::ptr::null_mut(),
                    self.overlapped.as_mut() as *mut Overlapped,
                    std::ptr::null_mut(),
                );
                self.beklemede = ok != 0;
                self.beklemede
            }
        }
    }

    impl Drop for IzlenenKlasor {
        fn drop(&mut self) {
            unsafe {
                if self.beklemede {
                    let ov_ptr = self.overlapped.as_mut() as *mut Overlapped;
                    if CancelIoEx(self.dir_handle, ov_ptr) != 0 {
                        let mut transferred = 0u32;
                        let _ = GetOverlappedResult(self.dir_handle, ov_ptr, &mut transferred, 1);
                    }
                    self.beklemede = false;
                }
                if !self.event_handle.is_null() {
                    let _ = CloseHandle(self.event_handle);
                }
                if !self.dir_handle.is_null() && self.dir_handle != INVALID_HANDLE_VALUE {
                    let _ = CloseHandle(self.dir_handle);
                }
            }
        }
    }

    pub(super) fn izlenen_goreli_uygun_mu(goreli: &Path) -> bool {
        desteklenen_uzanti_mi(goreli) && goreli.components().count() <= EN_DERIN_KLASOR + 1 && !atlanan_yol(goreli)
    }

    /// Klasor eklendi, silindi ya da adi degisti: icindeki dosyalar icin tek tek bildirim gelmez.
    pub(super) fn klasor_olayi(eylem: u32, goreli: &Path, tam: &Path) -> bool {
        eylem != DEGISTI
            && goreli.components().count() <= EN_DERIN_KLASOR
            && !atlanan_yol(goreli)
            && (tam.is_dir() || goreli.extension().is_none() && !tam.is_file())
    }

    fn atlanan_yol(goreli: &Path) -> bool {
        for bilesen in goreli.components() {
            if let Component::Normal(ad) = bilesen {
                if atlanacak_ad_mi(&ad.to_string_lossy()) {
                    return true;
                }
            }
        }
        false
    }

    pub(super) fn izleyici_dongusu(ayar: Ayarlar, dur: Arc<AtomicBool>) {
        unsafe {
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
        }
        if dur.load(Ordering::SeqCst) {
            return;
        }

        let klasorler = taranacak_klasorler(&ayar);
        if klasorler.is_empty() {
            return;
        }

        let mut izlenenler: Vec<IzlenenKlasor> = klasorler
            .into_iter()
            .take(AZAMI_IZLENEN_KLASOR)
            .filter_map(IzlenenKlasor::ac)
            .collect();
        if izlenenler.is_empty() {
            return;
        }

        let mut handles: Vec<*mut c_void> = izlenenler.iter().map(|k| k.event_handle).collect();
        let mut bekleyen: HashSet<PathBuf> = HashSet::new();
        let mut tam_tarama = false;
        // Bu andan once islenmez.
        let mut islenme: Option<Instant> = None;
        // Surekli yazilan bir dosya islemeyi sonsuza dek erteleyemez; hatadan sonraki bekleme de kisalmaz.
        let mut en_gec: Option<Instant> = None;
        let mut hata_bekleme = false;

        while !dur.load(Ordering::SeqCst) {
            if handles.is_empty() {
                break;
            }
            let ret = unsafe {
                WaitForMultipleObjects(handles.len() as u32, handles.as_ptr(), 0, BEKLEME_MS)
            };
            if dur.load(Ordering::SeqCst) {
                break;
            }

            if ret < handles.len() as u32 {
                let idx = ret as usize;
                let mut degisti = false;
                let mut transferred = 0u32;
                let ok = {
                    let k = &mut izlenenler[idx];
                    k.beklemede = false;
                    unsafe {
                        GetOverlappedResult(
                            k.dir_handle,
                            k.overlapped.as_mut() as *mut Overlapped,
                            &mut transferred,
                            0,
                        )
                    }
                };
                if ok != 0 && transferred == 0 {
                    // Tampon tasti: hangi dosyalarin degistigi bilinmiyor.
                    tam_tarama = true;
                    degisti = true;
                }
                if ok != 0 && transferred > 0 {
                    let k = &izlenenler[idx];
                    let bayt_len =
                        (transferred as usize).min(k.buf.len() * std::mem::size_of::<u32>());
                    let bayt = unsafe {
                        std::slice::from_raw_parts(k.buf.as_ptr() as *const u8, bayt_len)
                    };
                    for (eylem, goreli) in bildirim_kayitlarini_coz(bayt) {
                        let tam = k.kok.join(&goreli);
                        if izlenen_goreli_uygun_mu(&goreli) {
                            bekleyen.insert(tam);
                        } else if klasor_olayi(eylem, &goreli, &tam) {
                            tam_tarama = true;
                        } else {
                            continue;
                        }
                        degisti = true;
                    }
                }
                if degisti && !hata_bekleme {
                    let simdi = Instant::now();
                    islenme = Some((simdi + DEBOUNCE_SURE).min(*en_gec.get_or_insert(simdi + EN_GEC)));
                }
                if !izlenenler[idx].dinlemeyi_baslat() {
                    izlenenler.remove(idx);
                    handles = izlenenler.iter().map(|k| k.event_handle).collect();
                }
            } else if ret != WAIT_TIMEOUT {
                break;
            }

            if bekleyen.len() > EN_COK_BEKLEYEN {
                bekleyen.clear();
                tam_tarama = true;
            }
            if islenme.is_some_and(|t| Instant::now() >= t) {
                // Birden cok Ajan sureci aciksa indeksi yalniz biri gunceller.
                let tamam = !crate::kilit::arka_plan_gorevlisi()
                    || if tam_tarama { tam_guncelle(&ayar) } else { artimli_guncelle(&ayar, &bekleyen) };
                if tamam {
                    bekleyen.clear();
                    tam_tarama = false;
                }
                islenme = (!tamam).then(|| Instant::now() + YENIDEN_DENE);
                hata_bekleme = !tamam;
                en_gec = None;
            }
        }
    }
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

    #[test]
    fn batch_embed_yaniti_cozulur() {
        let gecerli = json!({
            "embeddings": [
                [0.1, 0.2, 0.3],
                [-0.5, 0.75, 1.0]
            ]
        });
        let vecs = batch_embed_yaniti_coz(&gecerli, 2).expect("2'li toplu yanıt çözülmeli");
        assert_eq!(vecs.len(), 2);
        assert_eq!(vecs[0].len(), 3);
        assert!((vecs[0][0] - 0.1).abs() < 1e-5);
        assert!((vecs[1][1] - 0.75).abs() < 1e-5);

        // Yanlis uzunluk None donmeli.
        assert!(batch_embed_yaniti_coz(&gecerli, 3).is_none());
        assert!(batch_embed_yaniti_coz(&gecerli, 1).is_none());

        // Bos ic vektor None donmeli.
        let bos_ic = json!({
            "embeddings": [
                [0.1, 0.2],
                []
            ]
        });
        assert!(batch_embed_yaniti_coz(&bos_ic, 2).is_none());

        // Eksik alan None donmeli.
        assert!(batch_embed_yaniti_coz(&json!({}), 1).is_none());
    }

    #[test]
    fn model_degisince_eski_vektor_kullanilmaz() {
        let dir = std::env::temp_dir().join(format!("ajan-hafiza-model-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let yol = dir.join("i.bin");
        let kayit = Kayit { yol: "a.md".into(), degisim: 1, ozet: "a".into(), vektor: vec![1.0] };
        kaydet_indeks(&yol, Indeks { embed_model: "eski".into(), kayitlar: vec![kayit] }).unwrap();
        assert_eq!(yukle_indeks(&yol).embed_model, "eski");
        // Yarim kalmis dosya bos indeks sayilip ustune yazilmaz: artimli guncelleme bunu None gorur.
        let b = std::fs::read(&yol).unwrap();
        assert!(coz_ikili(&b[..b.len() / 2]).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    #[test]
    fn izleyici_klasor_olayini_ve_derinligi_ayirir() {
        use win_izleyici::{izlenen_goreli_uygun_mu as uygun, klasor_olayi};
        assert!(uygun(Path::new(r"a\b\c\d\x.md")) && !uygun(Path::new(r"a\b\c\d\e\x.md")));
        assert!(!uygun(Path::new(r"node_modules\x.md")) && !uygun(Path::new("x.exe")));
        let yok = Path::new(r"C:\olmayan-klasor-ajan\x");
        assert!(klasor_olayi(2, Path::new("dersler"), yok));
        assert!(!klasor_olayi(3, Path::new("dersler"), yok), "icindeki yazma klasoru yeniden taratmaz");
        assert!(!klasor_olayi(2, Path::new("x.tmp"), yok));
        assert!(!klasor_olayi(1, Path::new(r".git\objects"), yok));
        assert!(klasor_olayi(2, Path::new(r"a\b\c\d"), yok) && !klasor_olayi(2, Path::new(r"a\b\c\d\e"), yok), "derindeki klasor zaten taranmaz");
        // Uzantisiz dosya klasor degildir.
        assert!(!klasor_olayi(1, Path::new("Makefile"), &std::env::current_exe().unwrap()));
    }

    #[test]
    fn ic_ice_klasorde_dosya_bir_kez() {
        let d = std::env::temp_dir().join(format!("ajan-hafiza-ic-{}", std::process::id()));
        std::fs::create_dir_all(d.join("Notlar")).unwrap();
        std::fs::write(d.join("a.md"), "a").unwrap();
        std::fs::write(d.join("Notlar").join("b.md"), "b").unwrap();
        assert_eq!(dosyalari_topla(&[d.clone(), d.join("Notlar")]).len(), 2);
        assert_eq!(dosyalari_topla(&[d.join("Notlar"), d.clone()]).len(), 2);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn metin_indeksi_ollama_olmadan_guncellenir() {
        let d = std::env::temp_dir().join(format!("ajan-hafiza-artimli-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let (yol, yeni, silinen) = (d.join("i.bin"), d.join("yeni.md"), d.join("silinen.md"));
        std::fs::write(&yeni, "türev notu").unwrap();
        let ayar = Ayarlar::default();
        let degisenler = HashSet::from([yeni.clone(), silinen.clone()]);
        let dene = |vektor: Vec<f32>| {
            let k = Kayit { yol: silinen.to_string_lossy().into(), degisim: 1, ozet: "x".into(), vektor };
            kaydet_indeks(&yol, Indeks { embed_model: "m".into(), kayitlar: vec![k] }).unwrap();
            let oldu = artimli_yola(&yol, &ayar, &degisenler, false);
            (oldu, yukle_indeks(&yol).kayitlar.iter().map(|k| k.yol.clone()).collect::<Vec<_>>())
        };
        assert_eq!(dene(vec![]), (true, vec![yeni.to_string_lossy().to_string()]));
        // Vektorlu indekse vektorsuz kayit karismaz; Ollama acilinca yeniden denenir.
        assert_eq!(dene(vec![1.0]), (false, vec![silinen.to_string_lossy().to_string()]));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn pdf_resmi_metin_sayilmaz() {
        let mut b = b"%PDF-1.4\n1 0 obj << /Filter /DCTDecode >> stream\n\xff\xd8\xff\xe0\0\x10(copkarakter)\nendstream endobj\n".to_vec();
        assert!(!pdf_okunur_metin(&b).starts_with("copkarakter"));
        b.extend(b"2 0 obj << >> stream\nBT (Statik dersi) Tj ET\nendstream endobj\n");
        assert_eq!(pdf_okunur_metin(&b), "Statik dersi");
    }

    #[test]
    fn dosya_izleyici_temiz_durur() {
        let izleyici = DosyaIzleyici::baslat(Ayarlar::default());
        let dur = Arc::clone(&izleyici.dur);
        assert!(!dur.load(Ordering::SeqCst));
        drop(izleyici);
        assert!(dur.load(Ordering::SeqCst));

        // FILE_NOTIFY_INFORMATION ikili kayit cozumleyici dogrulamasi.
        let mut buf = Vec::new();
        let ad1: Vec<u16> = "not.md".encode_utf16().collect();
        let ad1_len = (ad1.len() * 2) as u32;
        let rec1_len = (12 + ad1_len + 3) & !3;
        buf.extend_from_slice(&rec1_len.to_le_bytes());
        buf.extend_from_slice(&3u32.to_le_bytes());
        buf.extend_from_slice(&ad1_len.to_le_bytes());
        for u in &ad1 {
            buf.extend_from_slice(&u.to_le_bytes());
        }
        buf.resize(rec1_len as usize, 0);

        let ad2: Vec<u16> = "alt\\rapor.txt".encode_utf16().collect();
        let ad2_len = (ad2.len() * 2) as u32;
        buf.extend_from_slice(&0u32.to_le_bytes());
        buf.extend_from_slice(&1u32.to_le_bytes());
        buf.extend_from_slice(&ad2_len.to_le_bytes());
        for u in &ad2 {
            buf.extend_from_slice(&u.to_le_bytes());
        }

        let yollar = bildirim_kayitlarini_coz(&buf);
        let adlar: Vec<PathBuf> = yollar.into_iter().map(|(_, y)| y).collect();
        assert_eq!(adlar, vec![PathBuf::from("not.md"), PathBuf::from("alt\\rapor.txt")]);
    }
}
