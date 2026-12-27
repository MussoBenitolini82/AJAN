//! Kullanicinin kendi sesiyle ayar: cumleleri okutup kaydeder, sonra ses tanima ayarlarini bu kayitlarla olcer.
//! Kayitlar yalniz `%LOCALAPPDATA%\Ajan\ses_ornek\` altinda durur. Secili ayar butun cevirilerde buradan gecer.
mod olcum;
#[cfg(test)]
mod tests;

use crate::ayarlar::Ayarlar;
use crate::sesli::Ses;
use arayuz::Ui;
use guvenlik::fold;
use olcum::{Ornek, CUMLELER, EN_AZ_ORNEK};
use ortak::{GuardState, StopToken};
use serde::{Deserialize, Serialize};
use ses::kayit::{Anlik, Ayar, Denetim};
use ses::yazi::{Cevrilen, Cozme, Yazici};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Ekrana gore dinleme cozucusu; olcum sonunda kazanci varsa `ekrana_gore` acilir.
const EKRAN_COZUCU: Option<fn(&str, &[String]) -> String> = Some(crate::ekran_soz::duzelt);

const BIRAKILDI: &str = "Ses ayarı bırakıldı.";
pub const MODEL_YOK: &str = "Ses modeli ya da ajan_ses.dll bulunamadı.";

fn kilit<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

// ---------------------------------------------------------------------------
// Secili ayar
// ---------------------------------------------------------------------------

/// `ayarlar.json`daki `ses_ayari`. Varsayilan, ses ayari yapilmamis Ajan'in davranisidir.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct SesAyari {
    /// Model dosyasinin adi; bos ya da silinmisse varsayilan model.
    pub model: Option<String>,
    pub isin: u8,
    pub gurultu: bool,
    pub normalize: bool,
    /// `IPUCU_BICIMLERI`nden biri.
    pub ipucu: String,
}

impl Default for SesAyari {
    fn default() -> Self {
        let c = Cozme::default();
        SesAyari { model: None, isin: c.isin, gurultu: c.gurultu, normalize: c.normalize, ipucu: IPUCU_BICIMLERI[0].into() }
    }
}

/// "tam": terimler ve ornek cumleler; "terim": yalniz terimler; "ozel": kullanicinin sozcukleri ve ornek cumleler.
pub const IPUCU_BICIMLERI: &[&str] = &["tam", "terim", "ozel", "yok"];

impl SesAyari {
    /// DLL ve model yolu.
    pub fn bul(&self) -> Option<(PathBuf, PathBuf)> {
        ses::yazi::bul_tercihli(self.model.as_deref())
    }

    /// `yer`de bu ayarin modeli durur; baskasi varsa once o birakilir (ikisi birden ekran kartina sigmaz).
    pub fn hazirla<'a>(&self, yer: &'a mut Option<Yazici>) -> Result<&'a mut Yazici, String> {
        let (dll, model) = self.bul().ok_or(MODEL_YOK)?;
        if yer.as_ref().is_none_or(|y| y.model() != model) {
            *yer = None;
            *yer = Some(Yazici::yukle(&dll, &model)?);
        }
        yer.as_mut().ok_or_else(|| MODEL_YOK.into())
    }

    pub fn cevir(&self, y: &mut Yazici, pcm: &[f32], iptal: &AtomicBool) -> Result<Cevrilen, String> {
        let c = Cozme { isin: self.isin, gurultu: self.gurultu, normalize: self.normalize };
        y.cevir(pcm, &c, crate::sesli::ses_ipucu(&self.ipucu).as_deref(), iptal)
    }

    /// `eski`den farki, kullaniciya.
    fn fark(&self, eski: &SesAyari) -> String {
        let mut v = Vec::new();
        if self.model != eski.model {
            v.push(format!("ses modeli {}", self.model.as_deref().unwrap_or(ses::yazi::MODEL)));
        }
        if self.isin != eski.isin {
            v.push(format!("arama genişliği {}", self.isin));
        }
        let acik = |a: bool| if a { "açık" } else { "kapalı" };
        if self.gurultu != eski.gurultu {
            v.push(format!("gürültü temizleme {}", acik(self.gurultu)));
        }
        if self.normalize != eski.normalize {
            v.push(format!("kısık sesi yükseltme {}", acik(self.normalize)));
        }
        if self.ipucu != eski.ipucu {
            v.push(format!("ipucu biçimi “{}”", self.ipucu));
        }
        v.join(", ")
    }
}

/// Butun uretim yolunun kullandigi ayar.
pub fn secili() -> SesAyari {
    Ayarlar::yukle().ses_ayari
}

/// Simdiki modelden baska kurulu modeller.
fn baska_modeller(a: &SesAyari) -> Vec<String> {
    let simdiki = a.bul().and_then(|(_, m)| m.file_name().map(|m| m.to_string_lossy().into_owned()));
    // Ortam degiskeniyle secilen modeli ayar degistiremez.
    if std::env::var_os("AJAN_WHISPER_MODEL").is_some() {
        return Vec::new();
    }
    ses::yazi::kurulu_modeller().into_iter().filter(|m| Some(m) != simdiki.as_ref()).collect()
}

// ---------------------------------------------------------------------------
// Duyma guveni
// ---------------------------------------------------------------------------

/// Son ceviriler: ne zaman, sozluk duzeltmesinden gecmis sade sozcukler ve guvenleri. Diske yazilmaz.
#[allow(clippy::type_complexity)]
static DUYULANLAR: Mutex<VecDeque<(Instant, Vec<(String, f32)>)>> = Mutex::new(VecDeque::new());
const DUYULAN_SINIRI: usize = 6;
const DUYULAN_OMRU: Duration = Duration::from_secs(600);

pub fn sade_sozler(metin: &str) -> Vec<String> {
    metin
        .split_whitespace()
        .map(|w| fold(w.trim_matches(|c: char| !c.is_alphanumeric())).replace('’', "'"))
        .filter(|w| !w.is_empty())
        .collect()
}

/// Cevirinin metnini sozlukten gecirir ve guvenini `guven` icin saklar.
pub fn duyuldu(c: Cevrilen) -> String {
    let metin = crate::sozluk::duzelt(&c.metin);
    if !c.sozler.is_empty() {
        let ham: Vec<(String, f32)> =
            c.sozler.iter().filter_map(|(s, p)| sade_sozler(s).into_iter().next().map(|s| (s, *p))).collect();
        let son = sade_sozler(&metin);
        let guven = guveni_tasi(&ham, &son);
        let mut d = kilit(&DUYULANLAR);
        if d.len() == DUYULAN_SINIRI {
            d.pop_front();
        }
        d.push_back((Instant::now(), son.into_iter().zip(guven).collect()));
    }
    metin
}

/// Duzeltilmis metnin sozcuk guvenleri. Degisen sozcuk, yerine gectiklerinin en zayifini alir.
fn guveni_tasi(ham: &[(String, f32)], son: &[String]) -> Vec<f32> {
    let (n, m) = (ham.len(), son.len());
    // ortak[i][j]: ham[i..] ile son[j..] arasindaki en uzun ortak dizi.
    let mut ortak = vec![vec![0u32; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            ortak[i][j] = if ham[i].0 == son[j] { ortak[i + 1][j + 1] + 1 } else { ortak[i + 1][j].max(ortak[i][j + 1]) };
        }
    }
    let mut v = vec![1.0f32; m];
    let (mut i, mut j) = (0, 0);
    while j < m {
        let (i0, j0) = (i, j);
        while i < n && j < m && ham[i].0 != son[j] {
            if ortak[i + 1][j] >= ortak[i][j + 1] { i += 1 } else { j += 1 }
        }
        if i == n {
            j = m;
        }
        if j == m {
            i = n;
        }
        let en_zayif = ham[i0..i].iter().map(|h| h.1).fold(1.0, f32::min);
        v[j0..j].fill(en_zayif);
        if j < m {
            v[j] = ham[i].1;
            i += 1;
            j += 1;
        }
    }
    v
}

/// `metin`in en zayif sozcugunun guveni.
pub fn guven(metin: &str) -> Option<f32> {
    sozler(metin).map(|v| v.iter().map(|x| x.1).fold(1.0, f32::min))
}

/// Son duyulanlardan `metin`le eslesenin sade sozcukleri ve guvenleri. Uyandirma sozcugu atilmis ya da
/// devamiyla birlestirilmis metin de eslesir; yazilmis metin eslesmez.
pub fn sozler(metin: &str) -> Option<Vec<(String, f32)>> {
    let aranan = sade_sozler(metin);
    if aranan.is_empty() {
        return None;
    }
    let d = kilit(&DUYULANLAR);
    let taze: Vec<&[(String, f32)]> = d.iter().filter(|x| x.0.elapsed() < DUYULAN_OMRU).map(|x| x.1.as_slice()).collect();
    let bul = |v: &[(String, f32)]| {
        v.windows(aranan.len())
            .rfind(|w| w.iter().zip(&aranan).all(|(a, b)| a.0 == *b))
            .map(<[_]>::to_vec)
    };
    taze.iter().rev().find_map(|v| bul(v)).or_else(|| bul(&taze.concat()))
}

// ---------------------------------------------------------------------------
// Ornek dosyalari
// ---------------------------------------------------------------------------

fn ornek_klasoru() -> Option<PathBuf> {
    crate::veri_klasoru_yolu().map(|d| d.join("Ajan").join("ses_ornek"))
}

fn ornek_yolu(dizin: &Path, i: usize, uzanti: &str) -> PathBuf {
    dizin.join(format!("{:02}.{uzanti}", i + 1))
}

fn atlanan_yolu(dizin: &Path) -> PathBuf {
    dizin.join("atlanan.txt")
}

/// 16 kHz tek kanal 16 bit WAV.
fn wav_yaz(pcm: &[f32]) -> Vec<u8> {
    let boy = pcm.len() as u32 * 2;
    let mut b = Vec::with_capacity(44 + boy as usize);
    b.extend_from_slice(b"RIFF");
    b.extend((36 + boy).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend(16u32.to_le_bytes());
    b.extend([1u16, 1].iter().flat_map(|x| x.to_le_bytes()));
    b.extend([16_000u32, 32_000].iter().flat_map(|x| x.to_le_bytes()));
    b.extend([2u16, 16].iter().flat_map(|x| x.to_le_bytes()));
    b.extend_from_slice(b"data");
    b.extend(boy.to_le_bytes());
    b.extend(pcm.iter().flat_map(|x| ((x.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes()));
    b
}

/// Yalniz `wav_yaz` bicimi.
fn wav_oku(b: &[u8]) -> Option<Vec<f32>> {
    let bicim = b.get(20..36)?;
    if b.get(..4)? != b"RIFF" || bicim[..4] != [1, 0, 1, 0] || bicim[4..8] != 16_000u32.to_le_bytes() || bicim[14..] != [16, 0] {
        return None;
    }
    let veri = b.windows(4).position(|w| w == b"data")? + 8;
    Some(b.get(veri..)?.as_chunks::<2>().0.iter().map(|c| i16::from_le_bytes(*c) as f32 / 32767.0).collect())
}

fn ornek_kaydet(dizin: &Path, i: usize, pcm: &[f32]) -> Result<(), String> {
    let hata = |e: std::io::Error| format!("Ses örneği kaydedilemedi: {e}");
    // Metin en son yazilir: yarida kalan kayit ornek sayilmaz.
    let _ = std::fs::remove_file(ornek_yolu(dizin, i, "txt"));
    crate::dosya::atomik_yaz(&ornek_yolu(dizin, i, "wav"), wav_yaz(pcm)).map_err(hata)?;
    crate::dosya::atomik_yaz(&ornek_yolu(dizin, i, "txt"), CUMLELER[i].metin).map_err(hata)
}

/// Surum degisip cumle degistiyse eski kayit ornek sayilmaz.
fn kayitli_mi(dizin: &Path, i: usize) -> bool {
    std::fs::read_to_string(ornek_yolu(dizin, i, "txt")).is_ok_and(|m| m == CUMLELER[i].metin)
        && ornek_yolu(dizin, i, "wav").is_file()
}

fn atlananlar(dizin: &Path) -> Vec<usize> {
    let m = std::fs::read_to_string(atlanan_yolu(dizin)).unwrap_or_default();
    m.split_whitespace().filter_map(|s| s.parse().ok()).collect()
}

fn atla(dizin: &Path, i: usize) -> Result<(), String> {
    let mut v = atlananlar(dizin);
    v.push(i);
    let m: Vec<String> = v.iter().map(usize::to_string).collect();
    crate::dosya::atomik_yaz(&atlanan_yolu(dizin), m.join(" ")).map_err(|e| format!("Ses örneği kaydedilemedi: {e}"))
}

fn siradaki(dizin: &Path) -> Option<usize> {
    let atlanan = atlananlar(dizin);
    (0..CUMLELER.len()).find(|i| !atlanan.contains(i) && !kayitli_mi(dizin, *i))
}

/// Cok cumle atlandiysa kalanlar olcmeye yetmez: atlananlar yeniden sorulur.
fn atlananlari_ac(dizin: &Path) {
    if siradaki(dizin).is_none() && ornek_sayisi(dizin) < EN_AZ_ORNEK {
        let _ = std::fs::remove_file(atlanan_yolu(dizin));
    }
}

fn ornek_sayisi(dizin: &Path) -> usize {
    (0..CUMLELER.len()).filter(|i| kayitli_mi(dizin, *i)).count()
}

fn ornekleri_oku(dizin: &Path) -> Vec<Ornek> {
    (0..CUMLELER.len())
        .filter(|i| kayitli_mi(dizin, *i))
        .filter_map(|i| {
            let pcm = wav_oku(&std::fs::read(ornek_yolu(dizin, i, "wav")).ok()?)?;
            let ekran = CUMLELER[i].ekran.iter().map(|a| a.to_string()).collect();
            Some(Ornek { metin: CUMLELER[i].metin.into(), ekran, pcm })
        })
        .collect()
}

/// `NN.wav`, `NN.txt`, `atlanan.txt` ve `dosya::atomik_yaz`in yarim kalmis `.<pid>-<sira>.tmp` dosyalari.
fn ajanin_dosyasi(ad: &str) -> bool {
    let rakam = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let ad = ad
        .strip_suffix(".tmp")
        .and_then(|a| a.rsplit_once('.'))
        .filter(|(_, no)| no.split_once('-').is_some_and(|(pid, sira)| rakam(pid) && rakam(sira)))
        .map_or(ad, |(kok, _)| kok);
    ad == "atlanan.txt" || ad.split_once('.').is_some_and(|(no, uz)| no.len() == 2 && rakam(no) && matches!(uz, "wav" | "txt"))
}

/// Klasorde yalniz Ajan'in yazdigi dosyalari siler.
fn ornekleri_sil(dizin: &Path) -> String {
    let (mut silinen, mut kalan) = (0, 0);
    // Eski surumde daha cok cumle olabilir.
    for d in std::fs::read_dir(dizin).into_iter().flatten().flatten() {
        let ad = d.file_name().to_string_lossy().into_owned();
        if !ajanin_dosyasi(&ad) {
            continue;
        }
        match std::fs::remove_file(d.path()) {
            Ok(()) => silinen += usize::from(ad.ends_with(".wav")),
            Err(_) => kalan += 1,
        }
    }
    let _ = std::fs::remove_dir(dizin);
    match (silinen, kalan) {
        (_, 1..) => format!("{kalan} dosya silinemedi: `{}`", dizin.display()),
        (0, _) => "Kayıtlı ses örneğin yok.".into(),
        (n, _) => format!("{n} ses örneğin silindi. Seçilmiş ses ayarın duruyor."),
    }
}

// ---------------------------------------------------------------------------
// Kayit
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Istek {
    Atla,
    Tekrar,
    Bitir,
    Sil,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Bitis {
    Tamam,
    Istendi(Istek),
    /// Uzun sure ses gelmedi.
    Sustu,
    Durduruldu,
}

/// Dugmeli balon bu baslikla taninir (`sayfa.html`).
fn cumle_metni(i: usize, on: &str) -> String {
    format!("Ses ayarı {}/{} · {on}Şunu oku: “{}”", i + 1, CUMLELER.len(), CUMLELER[i].metin)
}

/// Dosyalar disinda kaydin disariyla bagi; testte sahtesi verilir.
struct Sahne<'a> {
    goster: &'a dyn Fn(&str),
    /// Tek cumle dinler; `iptal` olunca None.
    #[allow(clippy::type_complexity)]
    dinle: &'a dyn Fn(&dyn Fn() -> bool) -> Result<Option<Vec<f32>>, String>,
    durdu: &'a dyn Fn() -> bool,
    istek: &'a Mutex<Option<Istek>>,
}

/// Okunan cumleye gore cok kisa ya da cok kisik kayitta neden.
fn kayit_kusuru(i: usize, pcm: &[f32]) -> Option<&'static str> {
    let soz = CUMLELER[i].metin.split_whitespace().count();
    let tepe = pcm.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    if pcm.len() < soz * 16_000 / 7 {
        Some("Kısa geldi, bir daha. ")
    } else if tepe < 0.01 {
        Some("Sesin çok kısık geldi, biraz yaklaş. ")
    } else {
        None
    }
}

/// Kaydi olmayan ilk cumleden baslar. "Tekrar", yeni gosterilen cumleyi degil az once okunani yeniden alir.
fn kaydet(dizin: &Path, s: &Sahne) -> Result<Bitis, String> {
    let (mut son, mut yeniden) = (None, None);
    let (mut sessiz, mut kusurlu, mut on) = (0, 0, "");
    loop {
        if (s.durdu)() {
            return Ok(Bitis::Durduruldu);
        }
        let Some(i) = yeniden.or_else(|| siradaki(dizin)) else { return Ok(Bitis::Tamam) };
        (s.goster)(&cumle_metni(i, on));
        let kayit = (s.dinle)(&|| (s.durdu)() || kilit(s.istek).is_some())?;
        on = "";
        match kilit(s.istek).take() {
            Some(Istek::Atla) => {
                // Eskisi duran cumlede "atla" onu yeniden okumaktan vazgecmektir.
                if yeniden.take().is_none() {
                    atla(dizin, i)?;
                }
                (sessiz, kusurlu) = (0, 0);
                continue;
            }
            Some(Istek::Tekrar) => {
                yeniden = yeniden.or(son);
                (sessiz, kusurlu) = (0, 0);
                continue;
            }
            Some(b) => return Ok(Bitis::Istendi(b)),
            None => {}
        }
        if (s.durdu)() {
            return Ok(Bitis::Durduruldu);
        }
        let Some(pcm) = kayit else {
            sessiz += 1;
            if sessiz == 2 {
                return Ok(Bitis::Sustu);
            }
            on = "Duyamadım. ";
            continue;
        };
        sessiz = 0;
        // Ikinci kezde kabul edilir: esik bu mikrofona uymuyor olabilir.
        if let Some(k) = kayit_kusuru(i, &pcm).filter(|_| kusurlu == 0) {
            (kusurlu, on) = (1, k);
            continue;
        }
        ornek_kaydet(dizin, i, &pcm)?;
        kusurlu = 0;
        yeniden = None;
        son = Some(i);
    }
}

pub fn mikrofon_ayari() -> Ayar {
    Ayar { ham_mikrofon: Ayarlar::yukle().ham_mikrofon, ..Ayar::default() }
}

fn dinleme_ayari() -> Ayar {
    Ayar { baslama_bekle: Duration::from_secs(20), en_uzun: Duration::from_secs(25), ..mikrofon_ayari() }
}

// ---------------------------------------------------------------------------
// Olcum ve sonuc
// ---------------------------------------------------------------------------

type CevirHam<'a> = &'a mut dyn FnMut(&SesAyari, &[f32]) -> Result<Cevrilen, String>;

/// Olcer, gerekirse ayari `ayarlar.json`a yazar; kullaniciya soylenecek sonucu verir.
fn olc_ve_sec(dizin: &Path, ayar_yolu: &Path, olculur: &dyn Fn() -> bool, cevir: CevirHam, ilerle: &dyn Fn(&str)) -> Result<String, String> {
    let ornekler = ornekleri_oku(dizin);
    if ornekler.len() < EN_AZ_ORNEK {
        return Ok(format!(
            "{} cümle kayıtlı; ayarı seçmek için en az {EN_AZ_ORNEK} gerekiyor. “Sesimi ayarla” deyince kaldığı yerden sürer.",
            ornekler.len()
        ));
    }
    let ayar = Ayarlar::yoldan_yukle(ayar_yolu);
    let simdiki = ayar.ses_ayari;
    let k = olcum::sec(
        &simdiki,
        &baska_modeller(&simdiki),
        olculur,
        &ornekler,
        &mut |a, pcm| cevir(a, pcm).map(|c| crate::sozluk::duzelt(&c.metin)),
        &|n, toplam| {
            ilerle(&match toplam {
                0 => "Sesine göre ayarlar deneniyor…".into(),
                _ => format!("Sesine göre ayarlar deneniyor… {n}/{toplam}"),
            })
        },
    )?;
    if let Some((a, _)) = &k.yeni {
        let deger = serde_json::to_value(a).map_err(|e| e.to_string())?;
        Ayarlar::alanlari_kaydet(ayar_yolu, &[("ses_ayari", deger)]).map_err(|e| format!("Ses ayarı kaydedilemedi: {e}"))?;
    }
    let mut m = sonuc_metni(&k, &simdiki, &ornekler);
    let duyulan = &k.yeni.as_ref().map_or(&k.eski, |(_, o)| o).duyulan;
    if let Some(coz) = EKRAN_COZUCU {
        if let Some(e) = ekrana_gore_sec(&ornekler, duyulan, &coz, ayar_yolu)? {
            m.push_str(&format!("\n{e}"));
        }
    }
    Ok(m)
}

/// Ekrandaki adlara gore duzeltme kayitlarda belirgin kazandiriyorsa `ekrana_gore` acilir. Acik olan kapatilmaz;
/// kullanicinin sectigi ya da bir kez acilip sonradan kapatilan (`ekrana_gore_secildi`) yeniden acilmaz.
fn ekrana_gore_sec(ornekler: &[Ornek], duyulan: &[String], coz: &olcum::Cozucu, ayar_yolu: &Path) -> Result<Option<String>, String> {
    let s = olcum::ekran_olc(ornekler, duyulan, coz);
    let dogru = |ad| Ayarlar::ham_alan(ayar_yolu, ad).and_then(|v| v.as_bool()).unwrap_or(false);
    if dogru("ekrana_gore") || dogru("ekrana_gore_secildi") || !s.acilsin() {
        return Ok(None);
    }
    Ayarlar::alanlari_kaydet(ayar_yolu, &[("ekrana_gore", true.into()), ("ekrana_gore_secildi", true.into())]).map_err(|e| format!("Ses ayarı kaydedilemedi: {e}"))?;
    Ok(Some(format!(
        "Ekrana göre dinlemeyi de açtım: ekrandaki adlara bakınca {} cümle daha doğru anlaşıldı. İstemezsen “ekrana göre dinlemeyi kapat” de.",
        s.duzeltti
    )))
}

fn sonuc_metni(k: &olcum::Karar, simdiki: &SesAyari, ornekler: &[Ornek]) -> String {
    let n = ornekler.len();
    let once = k.eski.dogru_sayisi();
    let mut m = match &k.yeni {
        Some((a, o)) => {
            let sonra = o.dogru_sayisi();
            let kazanc = if sonra > once {
                format!("{n} cümleden {once} tanesi doğruydu, şimdi {sonra}")
            } else {
                let h = |o: &olcum::Olcum| o.hata.iter().sum::<u32>();
                format!("{n} cümlede {} sözcük yanlıştı, şimdi {}", h(&k.eski), h(o))
            };
            format!("Sesine göre ayarladım: {kazanc}. Değişen: {}.", a.fark(simdiki))
        }
        None => format!("{n} cümleden {once} tanesini doğru anladım. Belirgin daha iyi bir ayar çıkmadı, ayarına dokunmadım."),
    };
    let o = k.yeni.as_ref().map_or(&k.eski, |(_, o)| o);
    let yanlis: Vec<String> = (0..n)
        .filter(|i| !o.dogru[*i])
        .take(3)
        .map(|i| format!("- “{}” → “{}”", ornekler[i].metin, o.duyulan[i]))
        .collect();
    if !yanlis.is_empty() {
        m.push_str(&format!("\nHâlâ yanlış duyduklarım:\n{}", yanlis.join("\n")));
    }
    m
}

// ---------------------------------------------------------------------------
// Oturum ve komutlar
// ---------------------------------------------------------------------------

#[derive(Default)]
struct Oturum {
    istek: Mutex<Option<Istek>>,
    /// Cumle okutuluyor; "atla", "tekrar" ve "bitir" yalniz bu sirada komuttur.
    kayitta: AtomicBool,
}

static SUREN: Mutex<Option<Arc<Oturum>>> = Mutex::new(None);

/// Is parcacigi nasil biterse bitsin yeni oturum acilabilir.
struct Birak;
impl Drop for Birak {
    fn drop(&mut self) {
        *kilit(&SUREN) = None;
    }
}

/// "sesimi ayarla", "ses örneklerimi sil"; cumle okutulurken yazilan "atla", "tekrar", "bitir".
pub fn cumle(metin: &str) -> Option<String> {
    let kayitta = kilit(&SUREN).as_ref().is_some_and(|o| o.kayitta.load(Ordering::SeqCst));
    cumle_durumla(metin, kayitta).map(|a| format!("/ses-ayari {a}").trim_end().to_string())
}

fn cumle_durumla(metin: &str, kayitta: bool) -> Option<&'static str> {
    let sade = sade_sozler(metin);
    let mut s: Vec<&str> = sade.iter().map(String::as_str).collect();
    let dolgu = |w: &str| matches!(w, "ajan" | "lutfen" | "hadi" | "haydi" | "simdi" | "hey");
    while s.first().is_some_and(|w| dolgu(w)) {
        s.remove(0);
    }
    while s.last().is_some_and(|w| dolgu(w) || matches!(*w, "misin" | "misiniz" | "miyiz")) {
        s.pop();
    }
    // Mikrofonu ayarlanmamis kullanicida bu sozun kendisi de bozuk duyulur: "sesimi ayarlı", "sesimi ayarlan".
    if let [ilk, son] = s[..] {
        if matches!(ilk, "sesimi" | "sesime" | "sesimin" | "sesimiz" | "sesimizi") && son.starts_with("ayarl") && son.chars().count() <= 9
            && !son.starts_with("ayarlama") && !son.starts_with("ayarlad")
        {
            return Some("");
        }
    }
    Some(match s.join(" ").as_str() {
        "sesimi ayarla" | "sesimi ayarlar" | "sesimi ayarlayalim" | "sesime gore ayarla" | "sesime gore ayarlar" | "sesime gore ayarlan"
        | "sesime gore ayar yap" | "kendini sesime gore ayarla" | "kendini sesime gore ayarlar" | "konusmama gore ayarla"
        | "kendini konusmama gore ayarla" | "ses ayari yap" | "ses ayarini baslat" | "ses ayarina basla" | "sesimi ogren" | "sesimi tani"
        | "sesime alis" | "sesimi ayarlamaya devam et" | "ses ayarina devam et" | "ses ayarini surdur" => "",
        "ses orneklerimi sil" | "ses orneklerini sil" | "butun ses orneklerimi sil" | "ses orneklerimin hepsini sil" => "sil",
        "atla" | "bunu atla" | "gec" | "bunu gec" if kayitta => "atla",
        "tekrar" | "tekrarla" | "bir daha" | "yeniden" if kayitta => "tekrar",
        "bitir" | "bitti" | "yeter" | "ses ayarini bitir" if kayitta => "bitir",
        _ => return None,
    })
}

/// `/ses-ayari [atla|tekrar|bitir|olc|sil]`
pub fn komut_isle(arg: &str, ses: &Arc<Ses>, ui: &Ui, stop: &StopToken, mesgul: bool) -> String {
    let suren = kilit(&SUREN).clone();
    let iste = |i: Istek| {
        suren.as_ref().map(|o| {
            *kilit(&o.istek) = Some(i);
            String::new()
        })
    };
    let yok = || "Süren ses ayarı yok; başlatmak için “sesimi ayarla” de.".to_string();
    match fold(arg).as_str() {
        "atla" => iste(Istek::Atla).unwrap_or_else(yok),
        "tekrar" => iste(Istek::Tekrar).unwrap_or_else(yok),
        "bitir" => iste(Istek::Bitir).unwrap_or_else(yok),
        "sil" => iste(Istek::Sil).unwrap_or_else(|| ornek_klasoru().map_or_else(|| "Veri klasörü bulunamadı.".into(), |d| ornekleri_sil(&d))),
        a @ ("" | "basla" | "olc") => {
            if mesgul {
                return "Önce süren iş bitsin, sonra “sesimi ayarla” de.".into();
            }
            baslat(ses, ui, stop, a != "olc")
        }
        _ => "Kullanım: `/ses-ayari`, `/ses-ayari olc` (kayıtlı cümlelerle yeniden ölç), `/ses-ayari sil`".into(),
    }
}

fn baslat(ses: &Arc<Ses>, ui: &Ui, stop: &StopToken, kayit: bool) -> String {
    if stop.state() == GuardState::Stopped {
        return "Ajan durdurulmuş; devam ettirip yeniden söyle.".into();
    }
    let (Some(dizin), Some(ayar_yolu)) = (ornek_klasoru(), Ayarlar::yol()) else { return "Veri klasörü bulunamadı.".into() };
    if secili().bul().is_none() {
        return MODEL_YOK.into();
    }
    let oturum = Arc::new(Oturum::default());
    {
        let mut s = kilit(&SUREN);
        if s.is_some() {
            return "Ses ayarı zaten sürüyor.".into();
        }
        *s = Some(oturum.clone());
    }
    let birak = Birak;
    let (ses, ui, stop) = (ses.clone(), ui.clone(), stop.clone());
    let is = std::thread::Builder::new().name("ses-ayari".into()).spawn(move || {
        let _birak = birak;
        let m = oturumu_yurut(&oturum, &ses, &ui, &stop, &dizin, &ayar_yolu, kayit).unwrap_or_else(|e| e);
        ui.dinleme_bitti();
        if stop.state() == GuardState::Stopped { ui.say(&m) } else { ui.notify(&m) }
        // Model ayarla degismis olabilir; ilk sozde beklenmesin.
        ses.onceden_yukle();
    });
    if is.is_err() { "Ses ayarı başlatılamadı.".into() } else { String::new() }
}

fn ara_verildi(dizin: &Path, neden: &str) -> String {
    format!("{neden} {}/{} cümle kayıtlı; “sesimi ayarla” deyince kaldığı yerden sürer.", ornek_sayisi(dizin), CUMLELER.len())
}

fn oturumu_yurut(
    o: &Oturum,
    ses: &Arc<Ses>,
    ui: &Ui,
    stop: &StopToken,
    dizin: &Path,
    ayar_yolu: &Path,
    kayit: bool,
) -> Result<String, String> {
    let durdu = || stop.state() == GuardState::Stopped;
    if kayit {
        atlananlari_ac(dizin);
    }
    if kayit && siradaki(dizin).is_some() {
        ui.notify(&format!(
            "Sana kısa cümleler göstereceğim, her birini normal konuşur gibi oku. Bitince kendim geçerim; “atla”, “tekrar” ya da “bitir” için düğmeye bas ya da yaz. {}Kayıtlar yalnız bu bilgisayarda kalır.",
            if ornek_sayisi(dizin) > 0 { "Kaldığın yerden sürüyoruz. " } else { "" }
        ));
        // Mikrofon oturum boyunca birakilmaz: surekli dinleme okunan cumleyi komut sanmasin.
        let Some(mikrofon) = ses.mikrofon(&durdu)? else { return Ok(ara_verildi(dizin, "Durdum.")) };
        o.kayitta.store(true, Ordering::SeqCst);
        let bas = Instant::now();
        while bas.elapsed() < Duration::from_secs(4) && !durdu() && kilit(&o.istek).is_none() {
            std::thread::sleep(Duration::from_millis(50));
        }
        let ayar = dinleme_ayari();
        let bitis = kaydet(
            dizin,
            &Sahne {
                goster: &|m| ui.say(m),
                dinle: &|iptal| {
                    let r = mikrofon.dinle(&ayar, iptal, &|a: Anlik| ui.dinleme_goster(a.sure, a.seviye));
                    ui.dinleme_bitti();
                    r
                },
                durdu: &|| durdu() || mikrofon.birakildi(),
                istek: &o.istek,
            },
        );
        o.kayitta.store(false, Ordering::SeqCst);
        drop(mikrofon);
        match bitis? {
            Bitis::Istendi(Istek::Sil) => return Ok(ornekleri_sil(dizin)),
            Bitis::Sustu => return Ok(ara_verildi(dizin, "Ses gelmedi, ara verdim.")),
            Bitis::Durduruldu => return Ok(ara_verildi(dizin, "Durdum.")),
            Bitis::Tamam | Bitis::Istendi(_) => {}
        }
    }
    let iptal = AtomicBool::new(false);
    let _olcum = ses.olcum_basladi();
    let r = olc_ve_sec(
        dizin,
        ayar_yolu,
        &|| ses.olculur(),
        &mut |a, pcm| {
            // Olcum surerken "atla" ve "tekrar"in karsiligi yok.
            let birak = matches!(*kilit(&o.istek), Some(Istek::Bitir | Istek::Sil));
            if birak || durdu() {
                return Err(BIRAKILDI.into());
            }
            ses.ayarla_cevir(pcm, a, &iptal)
        },
        &|m| ui.say(m),
    );
    if *kilit(&o.istek) == Some(Istek::Sil) {
        return Ok(ornekleri_sil(dizin));
    }
    match r {
        Err(e) if e == BIRAKILDI => Ok("Ölçümü bıraktım, ayarın değişmedi. Kayıtların duruyor; “sesimi ayarla” deyince yeniden ölçerim.".into()),
        r => r,
    }
}

/// `ajan ses-ayari [olc|atla|sil]`: ayni is terminalde. Yarida birakmak icin Ctrl+C.
pub fn terminal(arg: &str) -> Result<String, String> {
    let (Some(dizin), Some(ayar_yolu)) = (ornek_klasoru(), Ayarlar::yol()) else { return Err("Veri klasörü bulunamadı.".into()) };
    // Acik Ajan surekli dinliyorsa okunan cumleyi komut sanar.
    let Some(_tek) = crate::kilit::TekOrnek::al(crate::kilit::VARSAYILAN_AD) else {
        return Err("Ajan açık; ona “sesimi ayarla” de ya da yaz.".into());
    };
    match fold(arg).as_str() {
        "sil" => return Ok(ornekleri_sil(&dizin)),
        "atla" => {
            if let Some(i) = siradaki(&dizin) {
                atla(&dizin, i)?;
            }
        }
        "" | "olc" => {}
        _ => return Err("Kullanım: ajan ses-ayari [olc|atla|sil]".into()),
    }
    secili().bul().ok_or(MODEL_YOK)?;
    if fold(arg) != "olc" {
        atlananlari_ac(&dizin);
        println!("Cümleleri normal konuşur gibi oku; bitince sıradaki gelir. Yarıda bırakmak için Ctrl+C.");
        let ayar = dinleme_ayari();
        let b = kaydet(
            &dizin,
            &Sahne {
                goster: &|m| println!("{m}"),
                dinle: &|iptal| {
                    ses::kayit::dinle_denetimli(&ayar, &Denetim { bitir: &|| false, iptal, basili: &|| false, izle: &|_| {} })
                },
                durdu: &|| false,
                istek: &Mutex::new(None),
            },
        )?;
        if b == Bitis::Sustu {
            return Ok(ara_verildi(&dizin, "Ses gelmedi, ara verdim."));
        }
    }
    let yazici = std::cell::RefCell::new(None);
    olc_ve_sec(
        &dizin,
        &ayar_yolu,
        &|| yazici.borrow().as_ref().is_some_and(Yazici::olculur),
        &mut |a, pcm| a.cevir(a.hazirla(&mut yazici.borrow_mut())?, pcm, &AtomicBool::new(false)),
        &|m| println!("{m}"),
    )
}
