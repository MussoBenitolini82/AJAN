//! Mikrofondan dinleme: WASAPI paylasimli mod, 16 kHz tek kanal f32 cikti, enerji tabanli
//! konusma algilama (`Vad`). Ses hicbir yere (diske, loga) yazilmaz.

use std::collections::VecDeque;
use std::time::Duration;

/// Dinleme ayarlari.
#[derive(Clone, Debug)]
pub struct Ayar {
    /// Konusma basladiktan sonra en uzun kayit suresi.
    pub en_uzun: Duration,
    /// Bu kadar sessizlik olunca kayit biter. `VARSAYILAN_SESSIZLIK` ise sure konusmanin
    /// uzunluguna gore secilir; baska her deger aynen gecerlidir.
    pub sessizlik: Duration,
    /// Bu sure icinde konusma baslamazsa `Ok(None)`.
    pub baslama_bekle: Duration,
}

/// Bu degerle bitis dinamiktir: kisa konusmada `KISA_SESSIZLIK`, uzunda `UZUN_SESSIZLIK`.
pub const VARSAYILAN_SESSIZLIK: Duration = Duration::from_millis(850);
const KISA_SESSIZLIK: Duration = Duration::from_millis(600);
const UZUN_SESSIZLIK: Duration = Duration::from_millis(900);
/// Bundan kisa konusma (sondaki sessizlik haric) kisa komut sayilir.
const KISA_KONUSMA: Duration = Duration::from_secs(2);

impl Default for Ayar {
    fn default() -> Self {
        Ayar {
            en_uzun: Duration::from_secs(15),
            sessizlik: VARSAYILAN_SESSIZLIK,
            baslama_bekle: Duration::from_secs(6),
        }
    }
}

/// Hedef ornekleme hizi.
pub(crate) const HEDEF_HZ: u32 = 16_000;
/// 20 ms'lik cerceve (16 kHz'de 320 ornek).
pub(crate) const CERCEVE: usize = 320;
const CERCEVE_MS: u128 = 20;
/// Konusma basindan onceki ~280 ms (ilk hece kesilmesin).
const ON_KAYIT_CERCEVE: usize = 14;
/// Konusma sonundan sonra birakilan ~200 ms.
const KUYRUK_CERCEVE: usize = 10;
/// Konusma baslamadan once tutulan en cok ses (~2 sn).
const ON_TAMPON_CERCEVE: usize = 100;

// ---------------------------------------------------------------------------
// Konusma algilama
// ---------------------------------------------------------------------------

/// Gurultu tabanini ogrenme suresi (15 x 20 ms = 300 ms).
const OGRENME_CERCEVE: usize = 15;
/// Baslama karari: son 5 cercevenin en az 3'u esigin ustunde ve son cerceve de ustte.
const BASLAMA_PENCERE: usize = 5;
const BASLAMA_GEREKEN: usize = 3;
/// Baslama esigi: tabanin 3 kati, en az mutlak alt sinir (~ -50 dBFS RMS).
const BASLAMA_KAT: f32 = 3.0;
const MUTLAK_BASLAMA: f32 = 0.003;
/// Devam esigi (histerezis): tabanin 2 kati, en az ~ -54 dBFS.
const DEVAM_KAT: f32 = 2.0;
const MUTLAK_DEVAM: f32 = 0.002;
/// Gurultu tabani sinirlari. Ilk ogrenmedeki ust sinir, kullanici hemen konusmaya basladiysa
/// tabanin konusmadan ogrenilip esigi asiri yukseltmesini engeller; sonra uyarlama yukseltebilir.
const TABAN_ALT: f32 = 1e-5;
const TABAN_ILK_UST: f32 = 0.005;

/// `Vad::cerceve` sonucu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Olay {
    /// Degisiklik yok.
    Yok,
    /// Konusma basladi; baslangic, bu cerceve dahil `geri` cerceve once.
    Basladi { geri: usize },
    /// Konusma bitti; son `sessiz` cerceve sessizdi.
    Bitti { sessiz: usize },
    /// `baslama_bekle` icinde konusma olmadi.
    ZamanAsimi,
}

/// Aygittan bagimsiz, 20 ms'lik cercevelerle calisan enerji tabanli konusma algilayici.
pub(crate) struct Vad {
    ogrenilen: Vec<f32>,
    taban: f32,
    sayac: usize,
    pencere: VecDeque<bool>,
    konusuyor: bool,
    bitti: bool,
    konusma_cerceve: usize,
    sessiz_sayac: usize,
    /// Kisa ve uzun konusmadan sonra beklenen sessizlik; sabit ayarda ikisi ayni.
    kisa_c: usize,
    uzun_c: usize,
    en_uzun_c: usize,
    bekle_c: usize,
}

fn cerceve_sayisi(sure: Duration) -> usize {
    (sure.as_millis().div_ceil(CERCEVE_MS) as usize).max(1)
}

impl Vad {
    pub(crate) fn yeni(ayar: &Ayar) -> Self {
        let (kisa, uzun) = match ayar.sessizlik {
            VARSAYILAN_SESSIZLIK => (KISA_SESSIZLIK, UZUN_SESSIZLIK),
            s => (s, s),
        };
        Vad {
            ogrenilen: Vec::with_capacity(OGRENME_CERCEVE),
            taban: TABAN_ALT,
            sayac: 0,
            pencere: VecDeque::with_capacity(BASLAMA_PENCERE),
            konusuyor: false,
            bitti: false,
            konusma_cerceve: 0,
            sessiz_sayac: 0,
            kisa_c: cerceve_sayisi(kisa),
            uzun_c: cerceve_sayisi(uzun),
            en_uzun_c: cerceve_sayisi(ayar.en_uzun),
            bekle_c: cerceve_sayisi(ayar.baslama_bekle),
        }
    }

    /// Ogrenilmis gurultu tabani (RMS).
    #[cfg(test)]
    pub(crate) fn taban(&self) -> f32 {
        self.taban
    }

    /// Bir cerceve (tercihen `CERCEVE` ornek) isler.
    pub(crate) fn cerceve(&mut self, ornekler: &[f32]) -> Olay {
        if self.bitti {
            return Olay::Yok;
        }
        let rms = rms_dc_siz(ornekler);
        self.sayac += 1;

        if self.konusuyor {
            self.konusma_cerceve += 1;
            let devam = (self.taban * DEVAM_KAT).max(MUTLAK_DEVAM);
            if rms > devam {
                self.sessiz_sayac = 0;
            } else {
                self.sessiz_sayac += 1;
            }
            let konusma = self.konusma_cerceve - self.sessiz_sayac;
            let yeter = if konusma < cerceve_sayisi(KISA_KONUSMA) { self.kisa_c } else { self.uzun_c };
            if self.sessiz_sayac >= yeter || self.konusma_cerceve >= self.en_uzun_c {
                self.bitti = true;
                return Olay::Bitti { sessiz: self.sessiz_sayac };
            }
            return Olay::Yok;
        }

        if self.ogrenilen.len() < OGRENME_CERCEVE {
            self.ogrenilen.push(rms);
            if self.ogrenilen.len() == OGRENME_CERCEVE {
                self.ogrenilen.sort_by(|a, b| a.total_cmp(b));
                // Alt ceyrek: konusma ya da cit varsa bile sessiz kisimdan ogrenir.
                self.taban = self.ogrenilen[self.ogrenilen.len() / 4].clamp(TABAN_ALT, TABAN_ILK_UST);
            }
        } else {
            let esik = (self.taban * BASLAMA_KAT).max(MUTLAK_BASLAMA);
            let ustte = rms > esik;
            if self.pencere.len() == BASLAMA_PENCERE {
                self.pencere.pop_front();
            }
            self.pencere.push_back(ustte);
            let adet = self.pencere.iter().filter(|&&b| b).count();
            if ustte && adet >= BASLAMA_GEREKEN {
                let ilk = self.pencere.iter().position(|&b| b).unwrap_or(0);
                let geri = self.pencere.len() - ilk;
                self.konusuyor = true;
                self.konusma_cerceve = geri;
                self.sessiz_sayac = 0;
                return Olay::Basladi { geri };
            }
            if !ustte {
                // Tabani uyarla: hizli dus, yavas yuksel.
                let a = if rms < self.taban { 0.2 } else { 0.02 };
                self.taban = (self.taban * (1.0 - a) + rms * a).max(TABAN_ALT);
            }
        }

        if self.sayac >= self.bekle_c {
            self.bitti = true;
            return Olay::ZamanAsimi;
        }
        Olay::Yok
    }
}

fn rms_dc_siz(x: &[f32]) -> f32 {
    if x.is_empty() {
        return 0.0;
    }
    let n = x.len() as f64;
    let ort = x.iter().map(|&v| v as f64).sum::<f64>() / n;
    let e: f64 = x
        .iter()
        .map(|&v| {
            let d = v as f64 - ort;
            d * d
        })
        .sum();
    (e / n).sqrt() as f32
}

// ---------------------------------------------------------------------------
// Bicim cozme, kanal ortalamasi, yeniden ornekleme
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OrnekTuru {
    F32,
    I16,
    I24,
    I32,
}

/// Aygitin verdigi ham ses bicimi.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Bicim {
    pub tur: OrnekTuru,
    pub kanal: usize,
    pub hz: u32,
    /// Bir cercevenin (tum kanallar) bayt sayisi.
    pub blok: usize,
}

impl Bicim {
    /// Kayan nokta mi, kanal, hiz ve blok hizalamasindan bicim cikarir. Ornek turu kap
    /// boyutundan (blok / kanal) secilir; boylece 24-in-32 bicimler 32 bit olarak okunur.
    pub(crate) fn coz(kayan: bool, kanal: usize, hz: u32, blok: usize) -> Result<Bicim, String> {
        if kanal == 0 || hz == 0 || blok == 0 || !blok.is_multiple_of(kanal) {
            return Err(format!("Desteklenmeyen ses biçimi: {kanal} kanal, {hz} Hz, blok {blok}"));
        }
        let kap = blok / kanal;
        let tur = match (kayan, kap) {
            (true, 4) => OrnekTuru::F32,
            (false, 2) => OrnekTuru::I16,
            (false, 3) => OrnekTuru::I24,
            (false, 4) => OrnekTuru::I32,
            _ => {
                return Err(format!(
                    "Desteklenmeyen ses biçimi: {} bit {}",
                    kap * 8,
                    if kayan { "kayan nokta" } else { "tamsayı" }
                ))
            }
        };
        Ok(Bicim { tur, kanal, hz, blok })
    }
}

fn ornek_oku(tur: OrnekTuru, b: &[u8]) -> f32 {
    match tur {
        OrnekTuru::F32 => {
            let v = f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
            if v.is_finite() {
                v.clamp(-1.0, 1.0)
            } else {
                0.0
            }
        }
        OrnekTuru::I16 => i16::from_le_bytes([b[0], b[1]]) as f32 / 32_768.0,
        OrnekTuru::I24 => (i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8) as f32 / 8_388_608.0,
        OrnekTuru::I32 => i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f32 / 2_147_483_648.0,
    }
}

/// Ham cerceveleri cozer ve kanallarin ortalamasini `cikti`ya ekler. Eksik son cerceve atlanir.
pub(crate) fn kanal_ortala(bicim: &Bicim, veri: &[u8], cikti: &mut Vec<f32>) {
    let kap = bicim.blok / bicim.kanal;
    let olcek = 1.0 / bicim.kanal as f32;
    cikti.reserve(veri.len() / bicim.blok);
    for c in veri.chunks_exact(bicim.blok) {
        let t: f32 = c.chunks_exact(kap).map(|o| ornek_oku(bicim.tur, o)).sum();
        cikti.push(t * olcek);
    }
}

/// Pencereli sinc (Blackman) ile akan veri uzerinde yeniden ornekleyici. Kesim, iki hizdan
/// kucugunun %40'inda (16 kHz icin 6,4 kHz); gecis bandi 8 kHz'den once biter, takma olmaz.
pub(crate) struct Ornekleyici {
    gecis: bool,
    adim: f64,
    /// Cekirdek yari genisligi (giris ornegi).
    yari: usize,
    /// Cekirdek tablosu: |d| * COZUNURLUK indeksli.
    tablo: Vec<f32>,
    gecmis: Vec<f32>,
    konum: f64,
}

const COZUNURLUK: usize = 128;
const SIFIR_GECIS: f64 = 16.0;
const KESIM_ORAN: f64 = 0.4;

impl Ornekleyici {
    pub(crate) fn yeni(kaynak: u32, hedef: u32) -> Self {
        if kaynak == hedef {
            return Ornekleyici {
                gecis: true,
                adim: 1.0,
                yari: 0,
                tablo: Vec::new(),
                gecmis: Vec::new(),
                konum: 0.0,
            };
        }
        // Giris ornegi basina cevrim cinsinden kesim frekansi.
        let fc = KESIM_ORAN * kaynak.min(hedef) as f64 / kaynak as f64;
        let yari = (SIFIR_GECIS / (2.0 * fc)).ceil() as usize;
        let n = yari * COZUNURLUK + 2;
        let pi = std::f64::consts::PI;
        let tablo = (0..n)
            .map(|i| {
                let d = i as f64 / COZUNURLUK as f64;
                let x = d / yari as f64;
                let w = if x >= 1.0 {
                    0.0
                } else {
                    0.42 + 0.5 * (pi * x).cos() + 0.08 * (2.0 * pi * x).cos()
                };
                let a = pi * 2.0 * fc * d;
                let s = if i == 0 { 1.0 } else { a.sin() / a };
                (s * w) as f32
            })
            .collect();
        let mut gecmis = Vec::with_capacity(yari + (kaynak as usize / 4).max(CERCEVE));
        gecmis.resize(yari, 0.0);
        Ornekleyici {
            gecis: false,
            adim: kaynak as f64 / hedef as f64,
            yari,
            tablo,
            gecmis,
            konum: yari as f64,
        }
    }

    fn cekirdek(&self, d: f64) -> f32 {
        let p = d.abs() * COZUNURLUK as f64;
        let i = p as usize;
        if i + 1 >= self.tablo.len() {
            return 0.0;
        }
        let f = (p - i as f64) as f32;
        self.tablo[i] * (1.0 - f) + self.tablo[i + 1] * f
    }

    /// Tek kanal girisi isler, hazir olan cikti orneklerini `cikti`ya ekler.
    pub(crate) fn isle(&mut self, giris: &[f32], cikti: &mut Vec<f32>) {
        if self.gecis {
            cikti.extend_from_slice(giris);
            return;
        }
        self.gecmis.extend_from_slice(giris);
        let h = self.yari as isize;
        loop {
            let taban = self.konum.floor() as isize;
            if taban + h >= self.gecmis.len() as isize {
                break;
            }
            let bas = (taban - h + 1).max(0) as usize;
            let son = (taban + h) as usize;
            let mut t = 0.0f32;
            let mut ag = 0.0f32;
            for (k, &x) in self.gecmis[bas..=son].iter().enumerate() {
                let w = self.cekirdek(self.konum - (bas + k) as f64);
                t += x * w;
                ag += w;
            }
            // Agirlik toplamina bolmek DC kazancini tam 1 yapar.
            cikti.push(if ag.abs() > 1e-6 { t / ag } else { 0.0 });
            self.konum += self.adim;
        }
        let at = ((self.konum.floor() as isize - h + 1).max(0) as usize).min(self.gecmis.len());
        if at > 0 {
            self.gecmis.drain(..at);
            self.konum -= at as f64;
        }
    }
}

/// Ham aygit verisini 16 kHz tek kanala ceviren zincir.
pub(crate) struct Donusturucu {
    bicim: Bicim,
    ornekleyici: Ornekleyici,
    tek: Vec<f32>,
}

impl Donusturucu {
    pub(crate) fn yeni(bicim: Bicim) -> Self {
        Donusturucu {
            bicim,
            ornekleyici: Ornekleyici::yeni(bicim.hz, HEDEF_HZ),
            tek: Vec::with_capacity((bicim.hz as usize / 4).max(CERCEVE)),
        }
    }

    pub(crate) fn besle(&mut self, veri: &[u8], cikti: &mut Vec<f32>) {
        self.tek.clear();
        kanal_ortala(&self.bicim, veri, &mut self.tek);
        self.ornekleyici.isle(&self.tek, cikti);
    }

    /// Aygit "sessiz" isaretli paket verdiginde: `cerceve` adet sifir.
    pub(crate) fn sessiz_besle(&mut self, cerceve: usize, cikti: &mut Vec<f32>) {
        self.tek.clear();
        self.tek.resize(cerceve, 0.0);
        self.ornekleyici.isle(&self.tek, cikti);
    }
}

// ---------------------------------------------------------------------------
// Kayit toplama (aygittan bagimsiz): ornek akisini Vad ile kesip konusmayi toplar
// ---------------------------------------------------------------------------

pub(crate) enum Sonuc {
    Devam,
    Tamam(Vec<f32>),
    Yok,
}

pub(crate) struct Toplayici {
    vad: Vad,
    bekleyen: Vec<f32>,
    on: VecDeque<f32>,
    kayit: Option<Vec<f32>>,
    hazir_kayit: Option<Vec<f32>>,
}

impl Toplayici {
    pub(crate) fn yeni(ayar: &Ayar) -> Self {
        let bekleyen_kap = (HEDEF_HZ as usize / 4) + CERCEVE;
        let on_kap = (ON_TAMPON_CERCEVE + 1) * CERCEVE;
        let kayit_kap = ((ayar.en_uzun.as_secs_f64() * HEDEF_HZ as f64).ceil() as usize
            + (ON_KAYIT_CERCEVE + BASLAMA_PENCERE) * CERCEVE)
            .clamp(HEDEF_HZ as usize * 4, HEDEF_HZ as usize * 30);
        Toplayici {
            vad: Vad::yeni(ayar),
            bekleyen: Vec::with_capacity(bekleyen_kap),
            on: VecDeque::with_capacity(on_kap),
            kayit: None,
            hazir_kayit: Some(Vec::with_capacity(kayit_kap)),
        }
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn basladi(&self) -> bool {
        self.kayit.is_some()
    }

    /// 16 kHz ornekleri ekler; kayit bittiyse sonucu dondurur.
    pub(crate) fn ekle(&mut self, ornekler: &[f32]) -> Sonuc {
        self.bekleyen.extend_from_slice(ornekler);
        let mut ofs = 0;
        let mut sonuc = Sonuc::Devam;
        while self.bekleyen.len() - ofs >= CERCEVE {
            let c = &self.bekleyen[ofs..ofs + CERCEVE];
            ofs += CERCEVE;
            let olay = self.vad.cerceve(c);
            match self.kayit.as_mut() {
                Some(k) => k.extend_from_slice(c),
                None => {
                    if self.on.len() >= ON_TAMPON_CERCEVE * CERCEVE {
                        self.on.drain(..CERCEVE);
                    }
                    self.on.extend(c.iter().copied());
                }
            }
            match olay {
                Olay::Yok => {}
                Olay::Basladi { geri } => {
                    let al = ((geri + ON_KAYIT_CERCEVE) * CERCEVE).min(self.on.len());
                    let bas = self.on.len() - al;
                    let mut k = self
                        .hazir_kayit
                        .take()
                        .unwrap_or_else(|| Vec::with_capacity(HEDEF_HZ as usize * 4));
                    k.clear();
                    let (d1, d2) = self.on.as_slices();
                    if bas < d1.len() {
                        k.extend_from_slice(&d1[bas..]);
                        k.extend_from_slice(d2);
                    } else {
                        k.extend_from_slice(&d2[bas - d1.len()..]);
                    }
                    self.on.clear();
                    self.kayit = Some(k);
                }
                Olay::Bitti { sessiz } => {
                    let mut k = self.kayit.take().unwrap_or_default();
                    let kes = sessiz.saturating_sub(KUYRUK_CERCEVE) * CERCEVE;
                    k.truncate(k.len().saturating_sub(kes));
                    sonuc = Sonuc::Tamam(k);
                    break;
                }
                Olay::ZamanAsimi => {
                    sonuc = Sonuc::Yok;
                    break;
                }
            }
        }
        if ofs == self.bekleyen.len() {
            self.bekleyen.clear();
        } else if ofs > 0 {
            self.bekleyen.drain(..ofs);
        }
        sonuc
    }

    /// Duvar saati sure asiminda eldekini verir.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn bitir(&mut self) -> Option<Vec<f32>> {
        self.kayit.take()
    }
}

// ---------------------------------------------------------------------------
// WASAPI
// ---------------------------------------------------------------------------

/// Varsayılan kayıt aygıtından 16 kHz tek kanal f32 (-1..1) ses alır. Konuşma başlayınca kaydeder,
/// `sessizlik` kadar susunca ya da `en_uzun` dolunca biter. `baslama_bekle` içinde konuşma yoksa Ok(None).
/// `iptal()` true dönerse en geç ~50 ms içinde Ok(None) ile çıkar. Konuşmanın başından ~200 ms önceki sesi de katar.
pub fn dinle(ayar: &Ayar, iptal: &dyn Fn() -> bool) -> Result<Option<Vec<f32>>, String> {
    dinle_bitirilebilir(ayar, &|| false, iptal)
}

/// 16 kHz icin 2. dereceden 100 Hz Butterworth yuksek geciren filtre (fan/ugultu/DC temizler).
pub(crate) struct YuksekGeciren {
    x1: f32,
    x2: f32,
    y1: f32,
    y2: f32,
}

impl YuksekGeciren {
    pub(crate) fn yeni() -> Self {
        Self { x1: 0.0, x2: 0.0, y1: 0.0, y2: 0.0 }
    }

    /// 16 kHz, fc = 100 Hz, Q = 0.7071 biquad katsayilari.
    pub(crate) fn isle(&mut self, pcm: &mut [f32]) {
        const B0: f32 = 0.972_613_9;
        const B1: f32 = -1.945_227_8;
        const B2: f32 = 0.972_613_9;
        const A1: f32 = -1.944_477_7;
        const A2: f32 = 0.945_977_9;
        for s in pcm.iter_mut() {
            let x0 = *s;
            let y0 = B0 * x0 + B1 * self.x1 + B2 * self.x2 - A1 * self.y1 - A2 * self.y2;
            self.x2 = self.x1;
            self.x1 = x0;
            self.y2 = self.y1;
            self.y1 = y0;
            *s = y0;
        }
    }
}

/// 100 Hz ugultu filtresi + nazik sessiz-bolum yumusatma (unsuz harfleri kesmeden dip ugultuyu alir).
pub fn gurultu_temizle(pcm: &mut [f32]) {
    if pcm.len() < CERCEVE {
        return;
    }
    let mut hp = YuksekGeciren::yeni();
    hp.isle(pcm);

    // Sadece cok dusuk gurultu tabaninin altini hafifce (-6 dB) yumusat; konusma unsuzlerini (s/s/k/t/f) asla kesme.
    let rmsler: Vec<f32> = pcm.chunks(CERCEVE).map(rms_dc_siz).collect();
    if rmsler.len() < 4 {
        return;
    }
    let mut sirali = rmsler.clone();
    sirali.sort_by(|a, b| a.total_cmp(b));
    let taban = sirali[sirali.len() / 7].max(1e-5);
    let ac_esik = (taban * 1.5).max(0.0015);
    let kapat_esik = (taban * 1.05).max(0.0008);

    let mut kazanc = 0.50f32;
    for (ci, parca) in pcm.chunks_mut(CERCEVE).enumerate() {
        let r = rmsler[ci];
        let hedef = if r >= ac_esik {
            1.0
        } else if r <= kapat_esik {
            0.30
        } else {
            let t = (r - kapat_esik) / (ac_esik - kapat_esik);
            0.30 + 0.70 * t
        };
        let adim = if hedef > kazanc { 0.80 } else { 0.12 };
        let yeni = kazanc + (hedef - kazanc) * adim;
        let n = parca.len().max(1) as f32;
        for (i, x) in parca.iter_mut().enumerate() {
            let g = kazanc + (yeni - kazanc) * (i as f32 / n);
            *x *= g;
        }
        kazanc = yeni;
    }
}

/// DC kaymasini kaldirir ve dusuk sesli laptop mikrofonunu Whisper icin ideal duzeye (-2 dBFS) ceker.
pub fn normalize_et(pcm: &mut [f32]) {
    if pcm.is_empty() {
        return;
    }
    let ort: f32 = pcm.iter().copied().sum::<f32>() / pcm.len() as f32;
    let mut tepe: f32 = 0.0;
    for x in pcm.iter_mut() {
        *x -= ort;
        let a = x.abs();
        if a > tepe {
            tepe = a;
        }
    }
    // Saf gurultuyu abartmamak icin en az 0.008 tepe ve en cok 10x kazanc.
    if tepe > 0.008 && tepe < 0.80 {
        let kazanc = (0.80 / tepe).min(10.0);
        for x in pcm.iter_mut() {
            *x = (*x * kazanc).clamp(-1.0, 1.0);
        }
    }
}

/// `dinle` ile aynıdır; ek olarak `bitir()` true olunca (ör. basılı tutma bırakılınca) sessizlik
/// beklemeden o ana kadar kaydedilen sesi döndürür.
pub fn dinle_bitirilebilir(
    ayar: &Ayar,
    bitir: &dyn Fn() -> bool,
    iptal: &dyn Fn() -> bool,
) -> Result<Option<Vec<f32>>, String> {
    #[cfg(windows)]
    {
        // COM bekcisi en son birakilir: tum COM nesneleri dinle_ic icinde dusurulur.
        let _com = wasapi::Com::baslat()?;
        let mut r = wasapi::dinle_ic(ayar, bitir, iptal)?;
        if let Some(ref mut pcm) = r {
            normalize_et(pcm);
        }
        Ok(r)
    }
    #[cfg(not(windows))]
    {
        #[cfg(target_os = "macos")]
        {
            use std::io::Read;
            use std::process::{Command, Stdio};
            let mut child = Command::new("rec")
                .args(["-q", "-r", "16000", "-c", "1", "-b", "16", "-e", "signed-integer", "-t", "raw", "-"])
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .or_else(|_| {
                    Command::new("ffmpeg")
                        .args(["-loglevel", "error", "-f", "avfoundation", "-i", ":0", "-ar", "16000", "-ac", "1", "-f", "s16le", "-"])
                        .stdout(Stdio::piped())
                        .stderr(Stdio::null())
                        .spawn()
                })
                .map_err(|_| "macOS mikrofon kaydi icin SoX (`brew install sox`) veya `ffmpeg` gerekli".to_string())?;
            let Some(mut out) = child.stdout.take() else {
                let _ = child.kill();
                return Err("Mikrofon akisi acilamadi".into());
            };
            let mut top = Toplayici::yeni(ayar);
            let mut bayt = [0u8; CERCEVE * 2];
            let mut pcm = [0.0f32; CERCEVE];
            let mut sonuc = None;
            loop {
                if iptal() {
                    break;
                }
                if bitir() {
                    sonuc = top.bitir();
                    break;
                }
                match out.read_exact(&mut bayt) {
                    Ok(()) => {
                        for (i, c) in bayt.chunks_exact(2).enumerate() {
                            pcm[i] = i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0;
                        }
                        match top.ekle(&pcm) {
                            Sonuc::Devam => {}
                            Sonuc::Tamam(v) => {
                                sonuc = Some(v);
                                break;
                            }
                            Sonuc::Yok => break,
                        }
                    }
                    Err(_) => break,
                }
            }
            let _ = child.kill();
            let _ = child.wait();
            if let Some(ref mut v) = sonuc {
                normalize_et(v);
            }
            Ok(sonuc)
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (ayar, bitir, iptal);
            Err("Mikrofon bulunamadı".into())
        }
    }
}

#[cfg(windows)]
pub(crate) mod wasapi {
    use super::*;
    use std::time::Instant;
    use windows::core::HRESULT;
    use windows::Win32::Foundation::{E_ACCESSDENIED, RPC_E_CHANGED_MODE};
    use windows::Win32::Media::Audio::{
        eCapture, eConsole, IAudioCaptureClient, IAudioClient, IMMDevice, IMMDeviceEnumerator,
        MMDeviceEnumerator, AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_E_DEVICE_INVALIDATED,
        AUDCLNT_E_SERVICE_NOT_RUNNING, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
        AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, WAVEFORMATEX, WAVEFORMATEXTENSIBLE,
        WAVE_FORMAT_PCM,
    };
    use windows::Win32::Media::KernelStreaming::WAVE_FORMAT_EXTENSIBLE;
    use windows::Win32::Media::Multimedia::{KSDATAFORMAT_SUBTYPE_IEEE_FLOAT, WAVE_FORMAT_IEEE_FLOAT};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
        COINIT_MULTITHREADED,
    };
    use windows::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL, THREAD_PRIORITY_NORMAL,
    };

    /// HRESULT_FROM_WIN32(ERROR_NOT_FOUND): varsayilan kayit aygiti yok.
    const HR_BULUNAMADI: HRESULT = HRESULT(0x8007_0490_u32 as i32);
    /// HRESULT_FROM_WIN32(ERROR_FILE_NOT_FOUND)
    const HR_DOSYA_YOK: HRESULT = HRESULT(0x8007_0002_u32 as i32);
    /// 100 ns biriminde paylasimli tampon suresi (200 ms).
    const TAMPON_HNS: i64 = 2_000_000;
    const UYKU: Duration = Duration::from_millis(10);
    /// Aygit veri vermeyi keserse duvar saati emniyet payi.
    const EMNIYET_PAYI: Duration = Duration::from_secs(2);

    /// Yalnizca kendi basariyla baslattigi COM'u kapatir.
    pub(crate) struct Com(bool);

    impl Com {
        pub(crate) fn baslat() -> Result<Com, String> {
            let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            if hr.is_ok() {
                // S_OK ya da S_FALSE: ikisi de CoUninitialize ile dengelenmeli.
                Ok(Com(true))
            } else if hr == RPC_E_CHANGED_MODE {
                // Is parcacigi baska kipte (STA) baslatilmis; ona dokunma.
                Ok(Com(false))
            } else {
                Err(format!("COM başlatılamadı (0x{:08X})", hr.0 as u32))
            }
        }
    }

    impl Drop for Com {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }

    struct Durdurucu<'a>(&'a IAudioClient);

    impl Drop for Durdurucu<'_> {
        fn drop(&mut self) {
            unsafe {
                let _ = self.0.Stop();
            }
        }
    }

    struct GorevBellegi(*mut WAVEFORMATEX);

    impl Drop for GorevBellegi {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { CoTaskMemFree(Some(self.0 as *const core::ffi::c_void)) };
            }
        }
    }

    /// Ses yakalama is parcaciginin onceligini `THREAD_PRIORITY_ABOVE_NORMAL` (1) yapar,
    /// kapsamdan cikarken `THREAD_PRIORITY_NORMAL` (0) olarak geri yukler.
    pub(crate) struct YuksekOncelik(bool);

    impl YuksekOncelik {
        pub(crate) fn ac() -> Self {
            let ok = unsafe {
                SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL).is_ok()
            };
            YuksekOncelik(ok)
        }
    }

    impl Drop for YuksekOncelik {
        fn drop(&mut self) {
            if self.0 {
                unsafe {
                    let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_NORMAL);
                }
            }
        }
    }

    pub(crate) fn hata(baglam: &str, e: &windows::core::Error) -> String {
        let c = e.code();
        if c == E_ACCESSDENIED {
            "Mikrofona erişim yok: Windows Ayarlar > Gizlilik > Mikrofon".into()
        } else if c == HR_BULUNAMADI || c == HR_DOSYA_YOK {
            "Mikrofon bulunamadı".into()
        } else if c == AUDCLNT_E_DEVICE_INVALIDATED {
            "Mikrofon bağlantısı kesildi".into()
        } else if c == AUDCLNT_E_SERVICE_NOT_RUNNING {
            "Windows ses hizmeti çalışmıyor".into()
        } else {
            format!("{baglam} (0x{:08X})", c.0 as u32)
        }
    }

    fn istemci_etkinlestir(aygit: &IMMDevice) -> Result<IAudioClient, String> {
        unsafe { aygit.Activate::<IAudioClient>(CLSCTX_ALL, None) }
            .map_err(|e| hata("Mikrofon açılamadı", &e))
    }

    /// Karisim bicimini cozer (WAVEFORMATEXTENSIBLE dahil). Yapilar packed: hizasiz okunur.
    ///
    /// # Safety
    /// `p`, gecerli bir WAVEFORMATEX(+cbSize ek bayt) bloguna isaret etmeli.
    unsafe fn karisim_bicimi(p: *const WAVEFORMATEX) -> Result<Bicim, String> {
        let w: WAVEFORMATEX = unsafe { std::ptr::read_unaligned(p) };
        let etiket = w.wFormatTag as u32;
        let kayan = if etiket == WAVE_FORMAT_IEEE_FLOAT {
            true
        } else if etiket == WAVE_FORMAT_EXTENSIBLE && w.cbSize >= 22 {
            let x: WAVEFORMATEXTENSIBLE =
                unsafe { std::ptr::read_unaligned(p as *const WAVEFORMATEXTENSIBLE) };
            let alt = x.SubFormat;
            alt == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT
        } else if etiket == WAVE_FORMAT_PCM || etiket == WAVE_FORMAT_EXTENSIBLE {
            false
        } else {
            return Err(format!("Desteklenmeyen ses biçimi (etiket {etiket})"));
        };
        Bicim::coz(kayan, w.nChannels as usize, w.nSamplesPerSec, w.nBlockAlign as usize)
    }

    /// Once dogrudan 16 kHz mono float ister; olmazsa aygitin karisim bicimini kullanir.
    /// `ek_bayrak`: mikrofonda 0, sistem sesinde AUDCLNT_STREAMFLAGS_LOOPBACK.
    pub(crate) fn istemci_ac(aygit: &IMMDevice, ek_bayrak: u32, tampon: i64) -> Result<(IAudioClient, Bicim), String> {
        let istemci = istemci_etkinlestir(aygit)?;
        let istek = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_IEEE_FLOAT as u16,
            nChannels: 1,
            nSamplesPerSec: HEDEF_HZ,
            nAvgBytesPerSec: HEDEF_HZ * 4,
            nBlockAlign: 4,
            wBitsPerSample: 32,
            cbSize: 0,
        };
        let r = unsafe {
            istemci.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                ek_bayrak | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
                tampon,
                0,
                &istek,
                None,
            )
        };
        match r {
            Ok(()) => {
                let b = Bicim { tur: OrnekTuru::F32, kanal: 1, hz: HEDEF_HZ, blok: 4 };
                return Ok((istemci, b));
            }
            Err(e) => {
                let c = e.code();
                if c == E_ACCESSDENIED
                    || c == AUDCLNT_E_DEVICE_INVALIDATED
                    || c == AUDCLNT_E_SERVICE_NOT_RUNNING
                {
                    return Err(hata("Mikrofon başlatılamadı", &e));
                }
            }
        }
        // Basarisiz Initialize sonrasi temiz bir istemciyle karisim bicimine don.
        drop(istemci);
        let istemci = istemci_etkinlestir(aygit)?;
        let karisim = unsafe { istemci.GetMixFormat() }
            .map_err(|e| hata("Mikrofon biçimi alınamadı", &e))?;
        let _serbest = GorevBellegi(karisim);
        if karisim.is_null() {
            return Err("Mikrofon biçimi alınamadı".into());
        }
        let bicim = unsafe { karisim_bicimi(karisim) }?;
        unsafe { istemci.Initialize(AUDCLNT_SHAREMODE_SHARED, ek_bayrak, tampon, 0, karisim, None) }
            .map_err(|e| hata("Mikrofon başlatılamadı", &e))?;
        Ok((istemci, bicim))
    }

    pub(super) fn dinle_ic(
        ayar: &Ayar,
        bitir: &dyn Fn() -> bool,
        iptal: &dyn Fn() -> bool,
    ) -> Result<Option<Vec<f32>>, String> {
        if iptal() {
            return Ok(None);
        }
        let _oncelik = YuksekOncelik::ac();
        let sayici: IMMDeviceEnumerator =
            unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
                .map_err(|e| hata("Ses aygıtları listelenemedi", &e))?;
        let aygit = unsafe { sayici.GetDefaultAudioEndpoint(eCapture, eConsole) }.map_err(|e| {
            if e.code() == E_ACCESSDENIED {
                hata("", &e)
            } else {
                "Mikrofon bulunamadı".to_string()
            }
        })?;
        if iptal() {
            return Ok(None);
        }
        let (istemci, bicim) = istemci_ac(&aygit, 0, TAMPON_HNS)?;
        let yakala: IAudioCaptureClient = unsafe { istemci.GetService() }
            .map_err(|e| hata("Mikrofon okuyucusu alınamadı", &e))?;
        if iptal() {
            return Ok(None);
        }
        unsafe { istemci.Start() }.map_err(|e| hata("Mikrofon başlatılamadı", &e))?;
        let _durdur = Durdurucu(&istemci);

        let mut donustur = Donusturucu::yeni(bicim);
        let mut filtre = YuksekGeciren::yeni();
        let mut topla = Toplayici::yeni(ayar);
        let mut ornekler: Vec<f32> = Vec::with_capacity(HEDEF_HZ as usize / 4);
        let acilis = Instant::now();
        let mut konusma_basi: Option<Instant> = None;
        let sessiz_bayrak = AUDCLNT_BUFFERFLAGS_SILENT.0 as u32;

        loop {
            if iptal() {
                return Ok(None);
            }
            if bitir() {
                return Ok(topla.bitir());
            }
            std::thread::sleep(UYKU);
            loop {
                let n = unsafe { yakala.GetNextPacketSize() }
                    .map_err(|e| hata("Mikrofon okunamadı", &e))?;
                if n == 0 {
                    break;
                }
                let mut veri: *mut u8 = std::ptr::null_mut();
                let mut cerceve: u32 = 0;
                let mut bayrak: u32 = 0;
                unsafe { yakala.GetBuffer(&mut veri, &mut cerceve, &mut bayrak, None, None) }
                    .map_err(|e| hata("Mikrofon okunamadı", &e))?;
                ornekler.clear();
                if bayrak & sessiz_bayrak != 0 || veri.is_null() {
                    donustur.sessiz_besle(cerceve as usize, &mut ornekler);
                } else {
                    let boy = cerceve as usize * bicim.blok;
                    // GetBuffer..ReleaseBuffer arasinda gecerli; yalniz okunur, saklanmaz.
                    let dilim = unsafe { std::slice::from_raw_parts(veri as *const u8, boy) };
                    donustur.besle(dilim, &mut ornekler);
                }
                unsafe { yakala.ReleaseBuffer(cerceve) }
                    .map_err(|e| hata("Mikrofon okunamadı", &e))?;
                filtre.isle(&mut ornekler);
                match topla.ekle(&ornekler) {
                    Sonuc::Devam => {}
                    Sonuc::Tamam(k) => return Ok(Some(k)),
                    Sonuc::Yok => return Ok(None),
                }
            }
            // Duvar saati emniyeti: aygit veri vermeyi keserse sonsuza kadar bekleme.
            if topla.basladi() {
                let bas = *konusma_basi.get_or_insert_with(Instant::now);
                if bas.elapsed() > ayar.en_uzun + EMNIYET_PAYI {
                    return Ok(topla.bitir());
                }
            } else if acilis.elapsed() > ayar.baslama_bekle + EMNIYET_PAYI {
                return Ok(None);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Testler
// ---------------------------------------------------------------------------

#[cfg(test)]
mod testler {
    use super::*;

    const HZ: f32 = 16_000.0;

    /// Belirlenimci gurultu (LCG), genlik [-a, a].
    struct Gurultu(u64);
    impl Gurultu {
        fn sonraki(&mut self, a: f32) -> f32 {
            self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            let u = ((self.0 >> 40) as f32) / ((1u64 << 24) as f32);
            (u * 2.0 - 1.0) * a
        }
    }

    fn gurultu(ms: usize, a: f32, g: &mut Gurultu) -> Vec<f32> {
        (0..ms * 16).map(|_| g.sonraki(a)).collect()
    }

    /// Konusma benzeri: 180 Hz + 720 Hz, 4 Hz hece zarfi (tamamen sifira inmez).
    fn konusma(ms: usize, a: f32, g: &mut Gurultu) -> Vec<f32> {
        let pi = std::f32::consts::PI;
        (0..ms * 16)
            .map(|i| {
                let t = i as f32 / HZ;
                let zarf = 0.6 + 0.4 * (2.0 * pi * 4.0 * t).sin();
                let s = (2.0 * pi * 180.0 * t).sin() * 0.7 + (2.0 * pi * 720.0 * t).sin() * 0.3;
                a * zarf * s + g.sonraki(a * 0.02)
            })
            .collect()
    }

    fn ayar(en_uzun_ms: u64, sessizlik_ms: u64, bekle_ms: u64) -> Ayar {
        Ayar {
            en_uzun: Duration::from_millis(en_uzun_ms),
            sessizlik: Duration::from_millis(sessizlik_ms),
            baslama_bekle: Duration::from_millis(bekle_ms),
        }
    }

    /// Tum olaylari (cerceve indeksiyle) toplar.
    fn calistir(vad: &mut Vad, ses: &[f32]) -> Vec<(usize, Olay)> {
        let mut v = Vec::new();
        for (i, c) in ses.as_chunks::<CERCEVE>().0.iter().enumerate() {
            let o = vad.cerceve(c);
            if o != Olay::Yok {
                v.push((i, o));
            }
        }
        v
    }

    #[test]
    fn varsayilan_ayar() {
        let a = Ayar::default();
        assert_eq!(a.en_uzun, Duration::from_secs(15));
        assert_eq!(a.sessizlik, Duration::from_millis(850));
        assert_eq!(a.baslama_bekle, Duration::from_secs(6));
    }

    #[test]
    fn tam_sessizlik_zaman_asimi() {
        let mut v = Vad::yeni(&ayar(15_000, 800, 2_000));
        let o = calistir(&mut v, &vec![0.0; 16 * 3000]);
        assert_eq!(o, vec![(99, Olay::ZamanAsimi)]);
    }

    #[test]
    fn gurultu_baslatmaz() {
        let mut g = Gurultu(1);
        let mut v = Vad::yeni(&ayar(15_000, 800, 3_000));
        let o = calistir(&mut v, &gurultu(4000, 0.01, &mut g));
        assert_eq!(o, vec![(149, Olay::ZamanAsimi)]);
        // Taban gurultunun RMS'ine (~0,0058) yakinsadi.
        assert!(v.taban() > 0.004 && v.taban() < 0.008, "{}", v.taban());
    }

    #[test]
    fn yuksek_gurultu_tabani_uyarlanir_ve_baslatmaz() {
        let mut g = Gurultu(9);
        let mut v = Vad::yeni(&ayar(15_000, 800, 10_000));
        let o = calistir(&mut v, &gurultu(10_000, 0.02, &mut g));
        assert_eq!(o, vec![(499, Olay::ZamanAsimi)]);
        assert!(v.taban() > 0.009, "{}", v.taban());
    }

    #[test]
    fn kisa_cit_baslatmaz() {
        let mut g = Gurultu(2);
        let mut ses = gurultu(1000, 0.002, &mut g);
        // Tek cercevelik yuksek cit, sonra iki cercevelik cit.
        for x in &mut ses[16 * 500..16 * 520] {
            *x = 0.6;
        }
        for (i, x) in ses[16 * 700..16 * 740].iter_mut().enumerate() {
            *x = if i % 2 == 0 { 0.5 } else { -0.5 };
        }
        ses.extend(gurultu(1500, 0.002, &mut g));
        let mut v = Vad::yeni(&ayar(15_000, 800, 2_000));
        let o = calistir(&mut v, &ses);
        assert_eq!(o, vec![(99, Olay::ZamanAsimi)]);
    }

    #[test]
    fn konusma_baslar_ve_sessizlikte_biter() {
        let mut g = Gurultu(3);
        let mut ses = gurultu(500, 0.001, &mut g);
        ses.extend(konusma(1000, 0.1, &mut g));
        ses.extend(gurultu(2000, 0.001, &mut g));
        let mut v = Vad::yeni(&ayar(15_000, 800, 6_000));
        let o = calistir(&mut v, &ses);
        assert_eq!(o.len(), 2, "{o:?}");
        let (bi, b) = o[0];
        let Olay::Basladi { geri } = b else { panic!("{o:?}") };
        let bas = bi + 1 - geri;
        assert!((24..=26).contains(&bas), "baslangic {bas}");
        let (si, s) = o[1];
        assert_eq!(s, Olay::Bitti { sessiz: 40 });
        // Konusma 75. cercevede biter; 800 ms (40 cerceve) sonra kapanir.
        assert!((113..=116).contains(&si), "bitis {si}");
    }

    /// `konusma_ms` konusup susunca bitisteki sessiz cerceve sayisi.
    fn bitis_sessizligi(ayar: &Ayar, konusma_ms: usize) -> usize {
        let mut g = Gurultu(10);
        let mut ses = gurultu(500, 0.001, &mut g);
        ses.extend(konusma(konusma_ms, 0.1, &mut g));
        ses.extend(gurultu(3000, 0.001, &mut g));
        let o = calistir(&mut Vad::yeni(ayar), &ses);
        match o[..] {
            [(_, Olay::Basladi { .. }), (_, Olay::Bitti { sessiz })] => sessiz,
            _ => panic!("{o:?}"),
        }
    }

    #[test]
    fn varsayilan_sessizlik_konusmaya_gore() {
        let a = Ayar::default();
        assert_eq!(bitis_sessizligi(&a, 600), 30); // 600 ms
        // Sondaki sessizlik sayilsaydi 1,8 sn'lik konusma uzun olurdu.
        assert_eq!(bitis_sessizligi(&a, 1800), 30);
        assert_eq!(bitis_sessizligi(&a, 2200), 45); // 900 ms
        assert_eq!(bitis_sessizligi(&a, 5000), 45);
        // Baska alanlar degisince de dinamik kalir (sohbet).
        let a = Ayar { baslama_bekle: Duration::from_secs(60), ..Ayar::default() };
        assert_eq!(bitis_sessizligi(&a, 600), 30);
    }

    #[test]
    fn ozel_sessizlik_aynen_gecerli() {
        for (ms, cerceve) in [(400, 20), (840, 42), (900, 45), (2200, 110)] {
            let a = ayar(60_000, ms, 8_000);
            assert_eq!(bitis_sessizligi(&a, 600), cerceve, "{ms}");
            assert_eq!(bitis_sessizligi(&a, 3000), cerceve, "{ms}");
        }
    }

    #[test]
    fn varsayilanda_duraksama_siniri() {
        // "Ajan... notlari ac": 500 ms'lik ara bolmez, 700 ms'lik ara boler.
        for (ara, bitis) in [(500, 1), (700, 2)] {
            let mut g = Gurultu(11);
            let mut ses = gurultu(400, 0.001, &mut g);
            ses.extend(konusma(500, 0.08, &mut g));
            ses.extend(gurultu(ara, 0.001, &mut g));
            let ikinci = ses.len() / CERCEVE;
            ses.extend(konusma(800, 0.08, &mut g));
            ses.extend(gurultu(1500, 0.001, &mut g));
            let o = calistir(&mut Vad::yeni(&Ayar::default()), &ses);
            assert!(matches!(o[1].1, Olay::Bitti { sessiz: 30 }), "{o:?}");
            assert_eq!(o[1].0 < ikinci, bitis == 2, "{ara}: {o:?}");
        }
    }

    #[test]
    fn nefes_arasi_bitirmez() {
        let mut g = Gurultu(4);
        let mut ses = gurultu(400, 0.001, &mut g);
        ses.extend(konusma(600, 0.08, &mut g));
        ses.extend(gurultu(500, 0.001, &mut g)); // 500 ms < 800 ms
        ses.extend(konusma(600, 0.08, &mut g));
        ses.extend(gurultu(1500, 0.001, &mut g));
        let mut v = Vad::yeni(&ayar(15_000, 800, 6_000));
        let o = calistir(&mut v, &ses);
        assert_eq!(o.len(), 2, "{o:?}");
        assert!(matches!(o[0].1, Olay::Basladi { .. }));
        assert!(matches!(o[1].1, Olay::Bitti { .. }));
        // Ikinci parca 105. cercevede biter.
        assert!(o[1].0 >= 105 + 39, "erken bitti: {o:?}");
    }

    #[test]
    fn en_uzun_sure_doldurur() {
        let mut g = Gurultu(5);
        let mut ses = gurultu(400, 0.001, &mut g);
        ses.extend(konusma(10_000, 0.1, &mut g));
        let mut v = Vad::yeni(&ayar(2_000, 800, 6_000));
        let o = calistir(&mut v, &ses);
        assert_eq!(o.len(), 2, "{o:?}");
        let Olay::Basladi { geri } = o[0].1 else { panic!("{o:?}") };
        let bas = o[0].0 + 1 - geri;
        assert!(matches!(o[1].1, Olay::Bitti { .. }));
        assert_eq!(o[1].0 + 1 - bas, 100, "{o:?}");
    }

    #[test]
    fn cok_sessiz_konusma_yakalanir() {
        // Sessiz oda (~ -75 dBFS) ve kisik konusma (~ -50 dBFS RMS).
        let mut g = Gurultu(6);
        let mut ses = gurultu(500, 0.0003, &mut g);
        ses.extend(konusma(800, 0.009, &mut g));
        ses.extend(gurultu(1500, 0.0003, &mut g));
        let mut v = Vad::yeni(&ayar(15_000, 800, 6_000));
        let o = calistir(&mut v, &ses);
        assert!(matches!(o.first(), Some((_, Olay::Basladi { .. }))), "{o:?}");
        assert!(matches!(o.get(1), Some((_, Olay::Bitti { .. }))), "{o:?}");
    }

    #[test]
    fn hemen_konusan_kullanici() {
        // Ilk 300 ms'nin cogu konusma: ust sinir sayesinde taban asiri yukselmez.
        let mut g = Gurultu(7);
        let mut ses = gurultu(60, 0.001, &mut g);
        ses.extend(konusma(1500, 0.05, &mut g));
        ses.extend(gurultu(1500, 0.001, &mut g));
        let mut v = Vad::yeni(&ayar(15_000, 800, 6_000));
        let o = calistir(&mut v, &ses);
        assert!(matches!(o.first(), Some((_, Olay::Basladi { .. }))), "{o:?}");
    }

    #[test]
    fn toplayici_on_kayit_ve_kuyruk() {
        let mut g = Gurultu(8);
        let mut ses = gurultu(1000, 0.001, &mut g);
        ses.extend(konusma(1000, 0.1, &mut g));
        ses.extend(gurultu(2000, 0.001, &mut g));
        let mut t = Toplayici::yeni(&ayar(15_000, 800, 6_000));
        let mut sonuc = None;
        // Duzensiz parca boylariyla besle.
        let mut i = 0;
        let mut boy = 7;
        while i < ses.len() {
            let j = (i + boy).min(ses.len());
            match t.ekle(&ses[i..j]) {
                Sonuc::Devam => {}
                Sonuc::Tamam(k) => {
                    sonuc = Some(k);
                    break;
                }
                Sonuc::Yok => panic!("zaman asimi"),
            }
            i = j;
            boy = boy * 3 % 1000 + 13;
        }
        let k = sonuc.expect("kayit yok");
        // ~200 ms on kayit + 1000 ms konusma + ~200 ms kuyruk.
        let ms = k.len() / 16;
        assert!((1340..=1480).contains(&ms), "{ms} ms");
        assert_eq!(k.len() % CERCEVE, 0);
        // On kayit gercekten konusmadan oncesini icerir: ilk 150 ms sessiz.
        assert!(rms(&k[..16 * 150]) < 0.002);
    }

    #[test]
    fn toplayici_zaman_asimi() {
        let mut t = Toplayici::yeni(&ayar(15_000, 800, 1_000));
        assert!(matches!(t.ekle(&vec![0.0; 16 * 900]), Sonuc::Devam));
        assert!(matches!(t.ekle(&vec![0.0; 16 * 200]), Sonuc::Yok));
    }

    // --- bicim ve yeniden ornekleme ---

    fn sinus(hz: u32, f: f32, ms: usize, a: f32) -> Vec<f32> {
        let n = hz as usize * ms / 1000;
        let w = 2.0 * std::f64::consts::PI * f as f64 / hz as f64;
        (0..n).map(|i| a * (w * i as f64).sin() as f32).collect()
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    /// Bas/son gecislerini atlayarak orta kismin RMS'i.
    fn orta_rms(x: &[f32]) -> f32 {
        let n = x.len();
        rms(&x[n / 4..n * 3 / 4])
    }

    fn ornekle(kaynak: u32, giris: &[f32]) -> Vec<f32> {
        let mut o = Ornekleyici::yeni(kaynak, HEDEF_HZ);
        let mut c = Vec::new();
        o.isle(giris, &mut c);
        c
    }

    #[test]
    fn ornekleme_gecis() {
        let g = sinus(16_000, 440.0, 100, 0.5);
        assert_eq!(ornekle(16_000, &g), g);
    }

    #[test]
    fn ornekleme_48k_genlik_ve_uzunluk() {
        let g = sinus(48_000, 1000.0, 1000, 0.5);
        let c = ornekle(48_000, &g);
        assert!((c.len() as i64 - 16_000).abs() < 40, "{}", c.len());
        let r = orta_rms(&c) / orta_rms(&g);
        assert!((r - 1.0).abs() < 0.02, "oran {r}");
    }

    #[test]
    fn ornekleme_44k1_genlik_ve_frekans() {
        let g = sinus(44_100, 440.0, 1000, 0.5);
        let c = ornekle(44_100, &g);
        assert!((c.len() as i64 - 16_000).abs() < 40, "{}", c.len());
        let r = orta_rms(&c) / orta_rms(&g);
        assert!((r - 1.0).abs() < 0.02, "oran {r}");
        // Frekans korunur: 0,5 sn'de ~440 sifir gecisi.
        let orta = &c[4000..12000];
        let gecis = orta.windows(2).filter(|w| (w[0] < 0.0) != (w[1] < 0.0)).count();
        assert!((gecis as i64 - 440).abs() <= 3, "{gecis}");
    }

    #[test]
    fn ornekleme_takma_yapmaz() {
        // Cikisin Nyquist'i (8 kHz) ustundeki tonlar > 40 dB bastirilmali.
        for &(hz, f) in &[(48_000u32, 12_000.0f32), (48_000, 8_500.0), (44_100, 9_500.0), (96_000, 20_000.0)] {
            let g = sinus(hz, f, 500, 0.5);
            let c = ornekle(hz, &g);
            let r = orta_rms(&c) / orta_rms(&g);
            assert!(r < 0.01, "{hz} Hz / {f} Hz: oran {r}");
        }
    }

    #[test]
    fn ornekleme_yukari() {
        let g = sinus(8_000, 1000.0, 1000, 0.5);
        let c = ornekle(8_000, &g);
        assert!((c.len() as i64 - 16_000).abs() < 80, "{}", c.len());
        let r = orta_rms(&c) / orta_rms(&g);
        assert!((r - 1.0).abs() < 0.03, "oran {r}");
    }

    #[test]
    fn ornekleme_parcali_ayni() {
        let g = sinus(48_000, 700.0, 300, 0.4);
        let tek = ornekle(48_000, &g);
        let mut o = Ornekleyici::yeni(48_000, HEDEF_HZ);
        let mut c = Vec::new();
        for p in g.chunks(97) {
            o.isle(p, &mut c);
        }
        assert_eq!(c.len(), tek.len());
        for (a, b) in c.iter().zip(&tek) {
            assert!((a - b).abs() < 1e-5);
        }
    }

    fn bayt_i16(ornek: &[i16]) -> Vec<u8> {
        ornek.iter().flat_map(|v| v.to_le_bytes()).collect()
    }

    #[test]
    fn kanal_ortalamasi_i16() {
        let b = Bicim::coz(false, 2, 48_000, 4).unwrap();
        assert_eq!(b.tur, OrnekTuru::I16);
        let veri = bayt_i16(&[16384, -16384, 16384, 16384, -32768, 0]);
        let mut c = Vec::new();
        kanal_ortala(&b, &veri, &mut c);
        assert_eq!(c, vec![0.0, 0.5, -0.5]);
    }

    #[test]
    fn kanal_ortalamasi_f32_dort_kanal() {
        let b = Bicim::coz(true, 4, 48_000, 16).unwrap();
        assert_eq!(b.tur, OrnekTuru::F32);
        let veri: Vec<u8> = [1.0f32, 0.0, 0.0, 1.0, f32::NAN, 0.4, 0.4, 0.4]
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        let mut c = Vec::new();
        kanal_ortala(&b, &veri, &mut c);
        assert_eq!(c.len(), 2);
        assert!((c[0] - 0.5).abs() < 1e-6);
        assert!((c[1] - 0.3).abs() < 1e-6);
    }

    #[test]
    fn ornek_cozme_24_ve_32_bit() {
        let b24 = Bicim::coz(false, 1, 48_000, 3).unwrap();
        assert_eq!(b24.tur, OrnekTuru::I24);
        // 0x400000 = +0.5, 0xC00000 = -0.5
        let veri = [0x00, 0x00, 0x40, 0x00, 0x00, 0xC0];
        let mut c = Vec::new();
        kanal_ortala(&b24, &veri, &mut c);
        assert_eq!(c, vec![0.5, -0.5]);

        let b32 = Bicim::coz(false, 2, 48_000, 8).unwrap();
        assert_eq!(b32.tur, OrnekTuru::I32);
        let veri: Vec<u8> = [i32::MIN, 0, 0x4000_0000, 0x4000_0000]
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        let mut c = Vec::new();
        kanal_ortala(&b32, &veri, &mut c);
        assert_eq!(c, vec![-0.5, 0.5]);
    }

    #[test]
    fn desteklenmeyen_bicim() {
        assert!(Bicim::coz(true, 2, 48_000, 16).is_err()); // 64 bit float
        assert!(Bicim::coz(false, 1, 48_000, 1).is_err()); // 8 bit
        assert!(Bicim::coz(false, 0, 48_000, 4).is_err());
        assert!(Bicim::coz(false, 2, 48_000, 5).is_err());
    }

    #[test]
    fn donusturucu_stereo_48k_ve_sessiz_paket() {
        let b = Bicim::coz(true, 2, 48_000, 8).unwrap();
        let mut d = Donusturucu::yeni(b);
        let s = sinus(48_000, 500.0, 500, 0.5);
        let veri: Vec<u8> = s.iter().flat_map(|v| [v.to_le_bytes(), v.to_le_bytes()]).flatten().collect();
        let mut c = Vec::new();
        d.besle(&veri, &mut c);
        d.sessiz_besle(4800, &mut c);
        assert!((c.len() as i64 - 9_600).abs() < 40, "{}", c.len());
        assert!((orta_rms(&c[..8000]) - orta_rms(&s)).abs() < 0.02);
        assert!(rms(&c[8200..]) < 1e-3);
    }

    #[test]
    fn gurultu_filtresi_ugultuyu_bastirir_konusmayi_korur() {
        let mut ugultu = sinus(16_000, 45.0, 500, 0.3);
        let once = orta_rms(&ugultu);
        let mut hp = YuksekGeciren::yeni();
        hp.isle(&mut ugultu);
        assert!(orta_rms(&ugultu) < once * 0.25, "45 Hz yeterince bastirilmadi");

        let mut g = Gurultu(42);
        let mut ses = gurultu(400, 0.015, &mut g);
        ses.extend(konusma(600, 0.2, &mut g));
        ses.extend(gurultu(400, 0.015, &mut g));
        let sessiz_once = rms(&ses[..16 * 300]);
        let konusma_once = rms(&ses[16 * 500..16 * 900]);
        gurultu_temizle(&mut ses);
        let sessiz_sonra = rms(&ses[..16 * 300]);
        let konusma_sonra = rms(&ses[16 * 500..16 * 900]);
        assert!(sessiz_sonra < sessiz_once * 0.55, "gurultu bastirilmadi: {sessiz_once} -> {sessiz_sonra}");
        assert!(konusma_sonra > konusma_once * 0.75, "konusma zayifladi: {konusma_once} -> {konusma_sonra}");
    }
}
