//! Mikrofondan dinleme: WASAPI paylasimli mod, 16 kHz tek kanal f32 cikti, enerji tabanli
//! konusma algilama (`Vad`). Ses hicbir yere (diske, loga) yazilmaz.

use std::collections::VecDeque;
use std::time::Duration;

/// Dinleme ayarlari.
#[derive(Clone, Debug)]
pub struct Ayar {
    /// Windows: surucunun gurultu engellemesini atla. Destek yoksa konusma kipine don.
    pub ham_mikrofon: bool,
    /// Konusma basladiktan sonra en uzun kayit suresi.
    pub en_uzun: Duration,
    /// Bu kadar sessizlik olunca kayit biter. `VARSAYILAN_SESSIZLIK` ise sure konusmanin
    /// uzunluguna gore secilir; baska her deger aynen gecerlidir.
    pub sessizlik: Duration,
    /// Sure konusmaya gore secilirken `KISA_KONUSMA`dan kisa sozun ("dur") bitis payi.
    pub kisa_sessizlik: Duration,
    /// Bu sure icinde konusma baslamazsa `Ok(None)`.
    pub baslama_bekle: Duration,
}

/// Bu degerle bitis dinamiktir: konusma uzadikca dusunme payi da uzar (`beklenen_sessizlik`).
pub const VARSAYILAN_SESSIZLIK: Duration = Duration::from_millis(850);
const KISA_KONUSMA: Duration = Duration::from_millis(1300);
/// Basili tutarken tek sinir: birakma olayi kaybolsa bile kayit bundan uzun surmez.
pub const BASILI_EN_UZUN: Duration = Duration::from_secs(120);

/// Bu kadar konusmadan sonra (sondaki sessizlik haric) kayit ne kadar susunca biter.
fn beklenen_sessizlik(konusma: Duration, kisa: Duration) -> Duration {
    if konusma < KISA_KONUSMA {
        return kisa;
    }
    Duration::from_millis(match konusma.as_millis() {
        0..2000 => 1050,
        2000..5000 => 1400,
        _ => 2000,
    })
}

/// Dinlerken saniyede ~10 kez verilen bilgi.
#[derive(Clone, Copy, Debug)]
pub struct Anlik<'a> {
    /// Konusma basladigindan (basili tutarken mikrofon acildigindan) beri gecen sure.
    pub sure: Duration,
    /// Son 100 ms'nin en yuksek ses duzeyi, 0-1.
    pub seviye: f32,
    /// Konusma basladiktan sonra ne zamandir susuluyor.
    pub sessiz: Duration,
    /// Dogal duraksamada: onceki duraksamadan beri kaydedilen ses. Sozcuk ortasindan bolunmez.
    pub parca: Option<&'a [f32]>,
}

/// Suren kaydin disaridan yonetimi. Butun islevler kayit is parcaciginda cagrilir; beklememelidir.
pub struct Denetim<'a> {
    /// true olunca o ana kadarki ses sessizlik beklenmeden doner.
    pub bitir: &'a dyn Fn() -> bool,
    pub iptal: &'a dyn Fn() -> bool,
    /// true oldukca kaydi yalniz `bitir`, `iptal` ve `BASILI_EN_UZUN` bitirir.
    pub basili: &'a dyn Fn() -> bool,
    pub izle: &'a dyn Fn(Anlik),
}

impl Default for Ayar {
    fn default() -> Self {
        Ayar {
            ham_mikrofon: false,
            en_uzun: Duration::from_secs(90),
            sessizlik: VARSAYILAN_SESSIZLIK,
            kisa_sessizlik: Duration::from_millis(1050),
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
/// Konusma baslamadan once tutulan en cok ses (~2 sn). Basili tutarken hepsi tutulur.
const ON_TAMPON_CERCEVE: usize = 100;
/// `Denetim::izle` araligi (100 ms).
const IZLEME_CERCEVE: usize = 5;
/// Dikte gurultu tahmini icin 400 ms sessizlik bekler.
const DURAKSAMA_CERCEVE: usize = 20;
/// Onizleme 280 ms'de baslar; bu, kaydi bitirme karari degildir.
const KOMUT_DURAKLAMA: usize = 14;
/// Onizleme sonundaki sessiz ornekler. Ajan bunlari son kayitla karsilastirir.
pub const ONIZLEME_SESSIZ_ORNEK: usize = KOMUT_DURAKLAMA * CERCEVE;
/// Birakinca sondaki sessizligin en cok bu kadari (1 sn) kalir; uzun sessizlikte model metin uydurur.
const BIRAKMA_KUYRUGU: usize = 50;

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
/// Gurultulu yerde konusma tabanin uc katina cikamayabilir: `TABAN_ILK_UST`ten sonra kat bu degerlere iner.
const BASLAMA_KAT_GURULTU: f32 = 2.0;
const DEVAM_KAT_GURULTU: f32 = 1.7;
/// Gurultu tabani sinirlari. Ilk ogrenmedeki ust sinir, kullanici hemen konusmaya basladiysa
/// tabanin konusmadan ogrenilip esigi asiri yukseltmesini engeller; sonra uyarlama yukseltebilir.
const TABAN_ALT: f32 = 1e-5;
const TABAN_ILK_UST: f32 = 0.005;
const TABAN_UST: f32 = 0.05;
/// Ilk 300 ms'de duzey bu orandan az oynuyorsa konusma degil surekli gurultudur (fan, klima).
const SABIT_ORAN: f32 = 1.6;
/// Konusurken taban, son 3 sn'nin en sessiz onda birinden yukseltilir: sonradan acilan fan ya da dusuk
/// ogrenilmis taban kaydi en uzun sureye kadar acik tutmasin. Hece aralari yuzunden konusmayi kesmez.
const CANLI_PENCERE: usize = 150;

fn kademeli_esik(taban: f32, kat: f32, kat_gurultu: f32, mutlak: f32) -> f32 {
    (taban * kat).min(TABAN_ILK_UST * kat).max(taban * kat_gurultu).max(mutlak)
}
fn baslama_esigi(taban: f32) -> f32 {
    kademeli_esik(taban, BASLAMA_KAT, BASLAMA_KAT_GURULTU, MUTLAK_BASLAMA)
}
fn devam_esigi(taban: f32) -> f32 {
    kademeli_esik(taban, DEVAM_KAT, DEVAM_KAT_GURULTU, MUTLAK_DEVAM)
}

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
    /// Onceki cerceve esigin ustundeydi.
    onceki_ustte: bool,
    /// Son `CANLI_PENCERE` cercevenin duzeyi.
    son_rms: VecDeque<f32>,
    /// Sessizlik ve bekleme sureleri kaydi bitirmez.
    basili: bool,
    /// None: konusmanin uzunluguna gore.
    sessiz_c: Option<usize>,
    kisa_sessiz: Duration,
    en_uzun_c: usize,
    bekle_c: usize,
}

fn cerceve_sayisi(sure: Duration) -> usize {
    (sure.as_millis().div_ceil(CERCEVE_MS) as usize).max(1)
}

impl Vad {
    pub(crate) fn yeni(ayar: &Ayar) -> Self {
        Vad {
            ogrenilen: Vec::with_capacity(OGRENME_CERCEVE),
            taban: TABAN_ALT,
            sayac: 0,
            pencere: VecDeque::with_capacity(BASLAMA_PENCERE),
            konusuyor: false,
            bitti: false,
            konusma_cerceve: 0,
            sessiz_sayac: 0,
            onceki_ustte: false,
            son_rms: VecDeque::with_capacity(CANLI_PENCERE),
            basili: false,
            sessiz_c: (ayar.sessizlik != VARSAYILAN_SESSIZLIK).then(|| cerceve_sayisi(ayar.sessizlik)),
            kisa_sessiz: ayar.kisa_sessizlik,
            en_uzun_c: cerceve_sayisi(ayar.en_uzun),
            bekle_c: cerceve_sayisi(ayar.baslama_bekle),
        }
    }

    /// Ogrenilmis gurultu tabani (RMS).
    #[cfg(test)]
    pub(crate) fn taban(&self) -> f32 {
        self.taban
    }

    /// Konusurken gecerli taban.
    fn canli_taban(&self) -> f32 {
        if self.son_rms.len() < CANLI_PENCERE {
            return self.taban;
        }
        self.taban.max(onda_bir(self.son_rms.iter().copied()).min(TABAN_UST))
    }

    /// Bir cerceve (tercihen `CERCEVE` ornek) isler.
    pub(crate) fn cerceve(&mut self, ornekler: &[f32]) -> Olay {
        if self.bitti {
            return Olay::Yok;
        }
        let rms = rms_dc_siz(ornekler);
        self.sayac += 1;
        if self.son_rms.len() == CANLI_PENCERE {
            self.son_rms.pop_front();
        }
        self.son_rms.push_back(rms);

        if self.konusuyor {
            self.konusma_cerceve += 1;
            let ustte = rms > devam_esigi(self.canli_taban());
            // Tek cercevelik tikirti (fare, klavye) sessizligi bozmaz.
            if ustte && self.onceki_ustte {
                self.sessiz_sayac = 0;
            } else {
                self.sessiz_sayac += 1;
            }
            self.onceki_ustte = ustte;
            let konusma = self.konusma_cerceve - self.sessiz_sayac;
            let yeter = self.sessiz_c.unwrap_or_else(|| {
                let konusma = Duration::from_millis((konusma as u128 * CERCEVE_MS) as u64);
                cerceve_sayisi(beklenen_sessizlik(konusma, self.kisa_sessiz))
            });
            if !self.basili && (self.sessiz_sayac >= yeter || self.konusma_cerceve >= self.en_uzun_c) {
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
                let (dusuk, yuksek) = (self.ogrenilen[OGRENME_CERCEVE / 4], self.ogrenilen[OGRENME_CERCEVE - 2]);
                let ust = if yuksek < dusuk * SABIT_ORAN { TABAN_UST } else { TABAN_ILK_UST };
                self.taban = dusuk.clamp(TABAN_ALT, ust);
            }
        } else {
            let ustte = rms > baslama_esigi(self.taban);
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
                self.onceki_ustte = true;
                return Olay::Basladi { geri };
            }
            if !ustte {
                // Tabani uyarla: hizli dus, yavas yuksel.
                let a = if rms < self.taban { 0.2 } else { 0.02 };
                self.taban = (self.taban * (1.0 - a) + rms * a).max(TABAN_ALT);
            }
        }

        if !self.basili && self.sayac >= self.bekle_c {
            self.bitti = true;
            return Olay::ZamanAsimi;
        }
        Olay::Yok
    }
}

/// En sessiz onda birin ust siniri.
fn onda_bir(x: impl Iterator<Item = f32>) -> f32 {
    let mut v: Vec<f32> = x.collect();
    if v.is_empty() {
        return 0.0;
    }
    let i = v.len() / 10;
    *v.select_nth_unstable_by(i, |a, b| a.total_cmp(b)).1
}

/// Canli algilamanin kacirdigi (kisik ya da ilk andan suren) konusmanin ilk cercevesi. Butun ses eldeyken
/// taban daha dogru bilinir.
fn sonradan_bul(rmsler: &[f32]) -> Option<usize> {
    if rmsler.len() < OGRENME_CERCEVE {
        return None;
    }
    let esik = baslama_esigi(onda_bir(rmsler.iter().copied()).clamp(TABAN_ALT, TABAN_UST));
    rmsler.windows(BASLAMA_PENCERE).enumerate().find_map(|(i, p)| {
        let ilk = p.iter().position(|r| *r > esik)?;
        (p.iter().filter(|r| **r > esik).count() >= BASLAMA_GEREKEN).then_some(i + ilk)
    })
}

/// RMS'i gosterge duzeyine cevirir: -60 dBFS -> 0, -15 dBFS -> 1.
fn seviye(rms: f32) -> f32 {
    ((20.0 * rms.max(1e-6).log10() + 60.0) / 45.0).clamp(0.0, 1.0)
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
    /// Mikrofon acildigindan beri islenen cerceve.
    toplam: usize,
    /// Son `izle` cagrisindan beri en yuksek duzey.
    tepe: f32,
    /// Kaydin onizlemeye verilmis kismi (ornek).
    verilen: usize,
    duraklama: usize,
}

impl Toplayici {
    pub(crate) fn yeni(ayar: &Ayar) -> Self {
        let bekleyen_kap = (HEDEF_HZ as usize / 4) + CERCEVE;
        let on_kap = (ON_TAMPON_CERCEVE + 1) * CERCEVE;
        let kayit_kap = ((ayar.en_uzun.as_secs_f64() * HEDEF_HZ as f64).ceil() as usize
            + (ON_KAYIT_CERCEVE + BASLAMA_PENCERE) * CERCEVE)
            .clamp(HEDEF_HZ as usize * 4, HEDEF_HZ as usize * (BASILI_EN_UZUN.as_secs() as usize + 1));
        Toplayici {
            vad: Vad::yeni(ayar),
            bekleyen: Vec::with_capacity(bekleyen_kap),
            on: VecDeque::with_capacity(on_kap),
            kayit: None,
            hazir_kayit: Some(Vec::with_capacity(kayit_kap)),
            toplam: 0,
            tepe: 0.0,
            verilen: 0,
            duraklama: DURAKSAMA_CERCEVE,
        }
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn basladi(&self) -> bool {
        self.kayit.is_some()
    }

    #[cfg(test)]
    fn ekle(&mut self, ornekler: &[f32]) -> Sonuc {
        self.isle(ornekler, false, &|_| {})
    }

    /// 16 kHz ornekleri ekler; kayit bittiyse sonucu dondurur.
    pub(crate) fn isle(&mut self, ornekler: &[f32], basili: bool, izle: &dyn Fn(Anlik)) -> Sonuc {
        self.vad.basili = basili;
        self.bekleyen.extend_from_slice(ornekler);
        let mut ofs = 0;
        let mut sonuc = Sonuc::Devam;
        while self.bekleyen.len() - ofs >= CERCEVE {
            let c = &self.bekleyen[ofs..ofs + CERCEVE];
            ofs += CERCEVE;
            let onceki_sessiz = self.vad.sessiz_sayac;
            let olay = self.vad.cerceve(c);
            self.toplam += 1;
            self.tepe = self.tepe.max(rms_dc_siz(c));
            match self.kayit.as_mut() {
                Some(k) => k.extend_from_slice(c),
                None => {
                    // Basili tutma tek tika donerse biriken fazlalik da atilir.
                    let fazla = (self.on.len() + CERCEVE).saturating_sub(ON_TAMPON_CERCEVE * CERCEVE);
                    if !basili && fazla > 0 {
                        self.on.drain(..fazla);
                    }
                    self.on.extend(c.iter().copied());
                }
            }
            match olay {
                Olay::Yok => {}
                Olay::Basladi { geri } => {
                    let ilk = self.on.len() / CERCEVE - geri.min(self.on.len() / CERCEVE);
                    // Basili tutarken hicbir soz atilmaz: esigin altinda kalmis daha erken konusma da katilir.
                    let ilk = if basili { self.kacan_konusma().map_or(ilk, |k| k.min(ilk)) } else { ilk };
                    self.kayda_gec(ilk);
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
            if basili && self.toplam >= cerceve_sayisi(BASILI_EN_UZUN) {
                sonuc = self.bitir().map_or(Sonuc::Yok, Sonuc::Tamam);
                break;
            }
            let durakladi = self.kayit.is_some() && self.vad.sessiz_sayac == self.duraklama;
            // Yeniden konusulursa bekleyen onizlemenin iznini hemen dusur.
            let devam = self.duraklama == KOMUT_DURAKLAMA && onceki_sessiz >= self.duraklama && self.vad.sessiz_sayac == 0;
            if durakladi || devam || self.toplam.is_multiple_of(IZLEME_CERCEVE) {
                let sure = if basili { self.toplam } else { self.kayit.as_ref().map_or(0, |k| k.len() / CERCEVE) };
                let parca = self.kayit.as_deref().filter(|_| durakladi).map(|k| &k[self.verilen..]);
                izle(Anlik {
                    sure: Duration::from_millis((sure as u128 * CERCEVE_MS) as u64),
                    seviye: seviye(self.tepe),
                    sessiz: Duration::from_millis((self.vad.sessiz_sayac as u128 * CERCEVE_MS) as u64),
                    parca,
                });
                self.tepe = 0.0;
                if let Some(k) = self.kayit.as_ref().filter(|_| durakladi) {
                    self.verilen = k.len();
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

    fn kacan_konusma(&mut self) -> Option<usize> {
        let r: Vec<f32> = self.on.make_contiguous().chunks_exact(CERCEVE).map(rms_dc_siz).collect();
        sonradan_bul(&r)
    }

    /// On tamponu `ilk` cerceveden (ve biraz oncesinden) baslayarak kayda aktarir.
    fn kayda_gec(&mut self, ilk: usize) {
        let bas = ilk.saturating_sub(ON_KAYIT_CERCEVE) * CERCEVE;
        let mut k = self.hazir_kayit.take().unwrap_or_default();
        k.clear();
        k.extend_from_slice(&self.on.make_contiguous()[bas..]);
        self.on.clear();
        self.kayit = Some(k);
    }

    /// Dugme birakilinca ya da sure asiminda eldekini verir; hic konusma yoksa None.
    pub(crate) fn bitir(&mut self) -> Option<Vec<f32>> {
        if self.kayit.is_none() {
            let ilk = self.kacan_konusma()?;
            self.kayda_gec(ilk);
        }
        let mut k = self.kayit.take()?;
        let kes = self.vad.sessiz_sayac.saturating_sub(BIRAKMA_KUYRUGU) * CERCEVE;
        k.truncate(k.len().saturating_sub(kes));
        Some(k)
    }
}

// ---------------------------------------------------------------------------
// WASAPI
// ---------------------------------------------------------------------------

/// Varsayılan kayıt aygıtından 16 kHz tek kanal f32 (-1..1) ses alır. Konuşma başlayınca kaydeder,
/// `sessizlik` kadar susunca ya da `en_uzun` dolunca biter. `baslama_bekle` içinde konuşma yoksa Ok(None).
/// `iptal()` true dönerse en geç ~50 ms içinde Ok(None) ile çıkar. Konuşmanın başından ~200 ms önceki sesi de katar.
pub fn dinle(ayar: &Ayar, iptal: &dyn Fn() -> bool) -> Result<Option<Vec<f32>>, String> {
    dinle_denetimli(ayar, &Denetim { bitir: &|| false, iptal, basili: &|| false, izle: &|_| {} })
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

/// `dinle` ile aynıdır; kayıt sürerken dışarıdan bitirilebilir, basılı tutulabilir ve izlenebilir.
/// Ses ham verilir: kısık sesi yükseltmek ses ayarına bağlıdır, onu `Yazici` yapar.
pub fn dinle_denetimli(ayar: &Ayar, denetim: &Denetim) -> Result<Option<Vec<f32>>, String> {
    dinle_kipi(ayar, denetim, false)
}

/// Onizlemeyi erken baslatir. Konusmaya devam edilirse otomatik bitis geri alinabilir.
pub fn dinle_komut(ayar: &Ayar, denetim: &Denetim) -> Result<Option<Vec<f32>>, String> {
    dinle_kipi(ayar, denetim, true)
}

fn dinle_kipi(ayar: &Ayar, denetim: &Denetim, komut: bool) -> Result<Option<Vec<f32>>, String> {
    #[cfg(windows)]
    {
        // COM bekcisi en son birakilir: tum COM nesneleri dinle_ic icinde dusurulur.
        let _com = wasapi::Com::baslat()?;
        wasapi::dinle_ic(ayar, denetim, komut)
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
            if komut { top.duraklama = KOMUT_DURAKLAMA; }
            let mut bayt = [0u8; CERCEVE * 2];
            let mut pcm = [0.0f32; CERCEVE];
            let mut sonuc = None;
            loop {
                if (denetim.iptal)() {
                    break;
                }
                if (denetim.bitir)() {
                    sonuc = top.bitir();
                    break;
                }
                match out.read_exact(&mut bayt) {
                    Ok(()) => {
                        for (i, c) in bayt.chunks_exact(2).enumerate() {
                            pcm[i] = i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0;
                        }
                        match top.isle(&pcm, (denetim.basili)(), denetim.izle) {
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
            Ok(sonuc)
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (ayar, denetim, komut);
            Err("Mikrofon bulunamadı".into())
        }
    }
}

#[cfg(windows)]
pub(crate) mod wasapi {
    use super::*;
    use std::time::Instant;
    use windows::core::{Interface, HRESULT};
    use windows::Win32::Foundation::{E_ACCESSDENIED, RPC_E_CHANGED_MODE};
    use windows::Win32::Media::Audio::{
        eCapture, eConsole, AudioCategory_Other, AudioCategory_Speech, AUDCLNT_STREAMOPTIONS_RAW, AudioClientProperties, IAudioCaptureClient, IAudioClient, IAudioClient2, IMMDevice, IMMDeviceEnumerator,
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
    /// 100 ns biriminde paylasimli tampon suresi (1 sn): is parcacigi gecikirse sozcuk kaybolmasin.
    const TAMPON_HNS: i64 = 10_000_000;
    const UYKU: Duration = Duration::from_millis(10);
    /// Aygit veri vermeyi keserse duvar saati emniyet payi.
    const EMNIYET_PAYI: Duration = Duration::from_secs(2);
    /// Dugme genelde son hece bitmeden birakilir.
    const BIRAKMA_PAYI: Duration = Duration::from_millis(200);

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

    /// Mikrofonu konusma tanima kipine alir: varsayilan kipte surucunun gurultu engellemesi unsuzleri silebiliyor.
    /// `Initialize`dan once cagrilir; aygit desteklemiyorsa varsayilan kip kalir.
    fn konusma_kipi(istemci: &IAudioClient) {
        let ozellik = AudioClientProperties {
            cbSize: std::mem::size_of::<AudioClientProperties>() as u32,
            eCategory: AudioCategory_Speech,
            ..Default::default()
        };
        let r = istemci.cast::<IAudioClient2>().and_then(|i| unsafe { i.SetClientProperties(&ozellik) });
        if let Err(e) = r {
            eprintln!("Mikrofon konuşma kipi açılamadı: {e}");
        }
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
        if ek_bayrak == 0 {
            konusma_kipi(&istemci);
        }
        standart_bicim(&istemci, ek_bayrak, tampon).map(|bicim| (istemci, bicim)).or_else(|e| {
            let c = e.code();
            if c == E_ACCESSDENIED || c == AUDCLNT_E_DEVICE_INVALIDATED || c == AUDCLNT_E_SERVICE_NOT_RUNNING {
                return Err(hata("Mikrofon başlatılamadı", &e));
            }
            karisim_ac(aygit, ek_bayrak, tampon)
        })
    }

    fn mikrofon_ac(aygit: &IMMDevice, ham: bool) -> Result<(IAudioClient, Bicim), String> {
        if ham {
            let istemci = istemci_etkinlestir(aygit)?;
            let ozellik = AudioClientProperties {
                cbSize: std::mem::size_of::<AudioClientProperties>() as u32,
                eCategory: AudioCategory_Other,
                Options: AUDCLNT_STREAMOPTIONS_RAW,
                ..Default::default()
            };
            let sonuc = istemci.cast::<IAudioClient2>()
                .and_then(|i| unsafe { i.SetClientProperties(&ozellik) })
                .and_then(|_| standart_bicim(&istemci, 0, TAMPON_HNS));
            match sonuc {
                Ok(bicim) => return Ok((istemci, bicim)),
                Err(e) if e.code() == E_ACCESSDENIED => return Err(hata("Mikrofon başlatılamadı", &e)),
                Err(e) => eprintln!("Ham ses desteklenmedi, konuşma kipine dönüldü: {e}"),
            }
        }
        istemci_ac(aygit, 0, TAMPON_HNS)
    }

    #[test]
    #[ignore = "Windows varsayilan mikrofonunu hazirlar, kaydi baslatmaz"]
    fn mikrofon_kipleri_kayit_baslamadan_hazirlanir() {
        let _com = Com::baslat().unwrap();
        let sayici: IMMDeviceEnumerator =
            unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }.unwrap();
        let aygit = unsafe { sayici.GetDefaultAudioEndpoint(eCapture, eConsole) }.unwrap();
        for ham in [false, true] {
            let (istemci, bicim) = mikrofon_ac(&aygit, ham).unwrap();
            let _okuyucu: IAudioCaptureClient = unsafe { istemci.GetService() }.unwrap();
            assert!(bicim.hz > 0 && bicim.kanal > 0);
        }
    }

    fn standart_bicim(istemci: &IAudioClient, ek_bayrak: u32, tampon: i64) -> windows::core::Result<Bicim> {
        let istek = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_IEEE_FLOAT as u16,
            nChannels: 1,
            nSamplesPerSec: HEDEF_HZ,
            nAvgBytesPerSec: HEDEF_HZ * 4,
            nBlockAlign: 4,
            wBitsPerSample: 32,
            cbSize: 0,
        };
        unsafe {
            istemci.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                ek_bayrak | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
                tampon,
                0,
                &istek,
                None,
            )
        }?;
        Ok(Bicim { tur: OrnekTuru::F32, kanal: 1, hz: HEDEF_HZ, blok: 4 })
    }

    // Basarisiz Initialize sonrasi temiz bir istemciyle karisim bicimine don.
    fn karisim_ac(aygit: &IMMDevice, ek_bayrak: u32, tampon: i64) -> Result<(IAudioClient, Bicim), String> {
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
        denetim: &Denetim,
        komut: bool,
    ) -> Result<Option<Vec<f32>>, String> {
        let iptal = denetim.iptal;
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
        let (istemci, bicim) = mikrofon_ac(&aygit, ayar.ham_mikrofon)?;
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
        if komut { topla.duraklama = KOMUT_DURAKLAMA; }
        let mut ornekler: Vec<f32> = Vec::with_capacity(HEDEF_HZ as usize / 4);
        let acilis = Instant::now();
        let mut konusma_basi: Option<Instant> = None;
        let mut birakildi: Option<Instant> = None;
        let sessiz_bayrak = AUDCLNT_BUFFERFLAGS_SILENT.0 as u32;

        loop {
            if iptal() {
                return Ok(None);
            }
            if birakildi.is_none() && (denetim.bitir)() {
                birakildi = Some(Instant::now());
            }
            // Birakma payinda da basili sayilir: yoksa kisik soz sure asimiyla atilir.
            let basili = (denetim.basili)() || birakildi.is_some();
            std::thread::sleep(UYKU);
            let okunan = (|| -> Result<Option<Sonuc>, String> {
                loop {
                let n = unsafe { yakala.GetNextPacketSize() }
                    .map_err(|e| hata("Mikrofon okunamadı", &e))?;
                if n == 0 {
                    return Ok(None);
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
                match topla.isle(&ornekler, basili, denetim.izle) {
                    Sonuc::Devam => {}
                    son => return Ok(Some(son)),
                }
            }
            })();
            match okunan {
                Ok(None | Some(Sonuc::Devam)) => {}
                Ok(Some(Sonuc::Tamam(k))) => return Ok(Some(k)),
                Ok(Some(Sonuc::Yok)) => return Ok(None),
                // Mikrofon koptu: o ana kadar soylenen kaybolmasin.
                Err(e) if topla.basladi() => {
                    eprintln!("{e}; o ana kadarki ses kullanılıyor");
                    return Ok(topla.bitir());
                }
                Err(e) => return Err(e),
            }
            // Tampon okunurken soz devam ettiyse otomatik bitis geri alinir.
            // Düğme ile bitirme bayragi ise bir sonraki okumada da aciktir.
            if komut && birakildi.is_some() && !(denetim.bitir)() {
                birakildi = None;
            }
            // Duraksama zaten kayittaysa ayni sessizligi tekrar bekleme.
            if birakildi.is_some_and(|b| b.elapsed() >= BIRAKMA_PAYI
                || (topla.basladi() && topla.vad.sessiz_sayac >= DURAKSAMA_CERCEVE)) {
                return Ok(topla.bitir());
            }
            // Duvar saati emniyeti: aygit veri vermeyi keserse sonsuza kadar bekleme.
            if basili {
                if acilis.elapsed() > BASILI_EN_UZUN + EMNIYET_PAYI {
                    return Ok(topla.bitir());
                }
            } else if topla.basladi() {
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
            ..Ayar::default()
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
        assert_eq!(a.en_uzun, Duration::from_secs(90));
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
        assert_eq!(bitis_sessizligi(&a, 600), 53); // 1050 ms -> 53 cerceve
        // Sondaki sessizlik sayilsaydi 1,8 sn'lik konusma uzun olurdu.
        assert_eq!(bitis_sessizligi(&a, 1800), 53);
        assert_eq!(bitis_sessizligi(&a, 2200), 70); // 1400 ms
        assert_eq!(bitis_sessizligi(&a, 4500), 70);
        assert_eq!(bitis_sessizligi(&a, 5500), 100); // 2000 ms
        assert_eq!(bitis_sessizligi(&a, 30_000), 100);
        // Baska alanlar degisince de dinamik kalir (sohbet).
        let a = Ayar { baslama_bekle: Duration::from_secs(60), ..Ayar::default() };
        assert_eq!(bitis_sessizligi(&a, 600), 53);
    }

    #[test]
    fn kisa_soz_payi_yalniz_kisa_sozu_etkiler() {
        let a = Ayar { kisa_sessizlik: Duration::from_millis(700), ..Ayar::default() };
        assert_eq!(bitis_sessizligi(&a, 400), 35);
        assert_eq!(bitis_sessizligi(&a, 1000), 35);
        assert_eq!(bitis_sessizligi(&a, 1800), 53);
        assert_eq!(bitis_sessizligi(&a, 5500), 100);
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
        // "Ajan... notlari ac": 900 ms'lik ara bolmez, 1200 ms'lik ara boler.
        // 900 ms'lik arada iki parca birlesince toplam sure 2 sn'yi gectigi icin bitis 70 cerceve (1400 ms).
        for (ara, bitis, beklenen_sessiz) in [(900, 1, 70), (1200, 2, 53)] {
            let mut g = Gurultu(11);
            let mut ses = gurultu(400, 0.001, &mut g);
            ses.extend(konusma(500, 0.08, &mut g));
            ses.extend(gurultu(ara, 0.001, &mut g));
            let ikinci = ses.len() / CERCEVE;
            ses.extend(konusma(800, 0.08, &mut g));
            ses.extend(gurultu(1500, 0.001, &mut g));
            let o = calistir(&mut Vad::yeni(&Ayar::default()), &ses);
            assert!(
                matches!(o[1].1, Olay::Bitti { sessiz } if sessiz == beklenen_sessiz),
                "{ara}: {o:?}"
            );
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
    fn gurultude_sessizlik_algilanir() {
        // Bastan beri suren gurultu, sonradan acilan fan ve arada fare tikirtisi.
        for (once, sonra) in [(0.05f32, 0.05f32), (0.001, 0.03), (0.02, 0.06)] {
            let mut g = Gurultu(21);
            let mut ses = gurultu(600, once, &mut g);
            let mut k = konusma(3000, 0.4, &mut g);
            k.iter_mut().for_each(|x| *x += g.sonraki(sonra));
            ses.extend(k);
            let son = ses.len() / CERCEVE;
            ses.extend(gurultu(8000, sonra, &mut g));
            for i in (son..ses.len() / CERCEVE).step_by(25) {
                ses[i * CERCEVE + 40] = 0.9;
                ses[i * CERCEVE + 41] = -0.9;
            }
            let o = calistir(&mut Vad::yeni(&Ayar::default()), &ses);
            assert!(matches!(o[..], [(b, Olay::Basladi { .. }), (_, Olay::Bitti { .. })] if b > 28), "{once}: {o:?}");
            let gecikme = (o[1].0 - son) * 20;
            assert!((1100..=4300).contains(&gecikme), "{once}/{sonra}: {gecikme} ms");
        }
    }

    #[test]
    fn surekli_konusma_ortasindan_kesilmez() {
        // 85 sn hic susmadan, sonra kisilan sesle suren konusma.
        let mut g = Gurultu(22);
        let mut ses = gurultu(500, 0.001, &mut g);
        ses.extend(konusma(80_000, 0.2, &mut g));
        ses.extend(konusma(5_000, 0.05, &mut g));
        let son = ses.len() / CERCEVE;
        ses.extend(gurultu(4000, 0.001, &mut g));
        let o = calistir(&mut Vad::yeni(&Ayar::default()), &ses);
        assert_eq!(o.len(), 2, "{o:?}");
        assert!(o[1].0 >= son + 90, "{o:?}");
    }

    /// Basili tutarken `ses`i isler, sonra birakir.
    fn basili_kayit(ses: &[f32]) -> Option<Vec<f32>> {
        let mut t = Toplayici::yeni(&Ayar::default());
        for p in ses.chunks(777) {
            assert!(matches!(t.isle(p, true, &|_| {}), Sonuc::Devam), "basiliyken bitti");
        }
        t.bitir()
    }

    #[test]
    fn basili_tutma_sessizlikte_ve_gec_konusmada_kesilmez() {
        let mut g = Gurultu(23);
        // 20 sn dusunme, konusma, 10 sn dusunme, konusma.
        let mut ses = gurultu(20_000, 0.001, &mut g);
        ses.extend(konusma(1500, 0.1, &mut g));
        ses.extend(gurultu(10_000, 0.001, &mut g));
        ses.extend(konusma(1500, 0.1, &mut g));
        let k = basili_kayit(&ses).unwrap();
        let ms = k.len() / 16;
        assert!((13_000..=13_600).contains(&ms), "{ms}");
        assert!(rms(&k[k.len() - 16_000..]) > 0.02, "son sozler kayip");
        // Sondaki uzun sessizlik 1 sn'ye iner.
        ses.extend(gurultu(6_000, 0.001, &mut g));
        let ms2 = basili_kayit(&ses).unwrap().len() / 16;
        assert!((900..=1100).contains(&(ms2 - ms)), "{ms} {ms2}");
        assert!(basili_kayit(&gurultu(15_000, 0.002, &mut g)).is_none(), "konusma yok");
        assert!(basili_kayit(&[]).is_none());
    }

    #[test]
    fn basili_tutarken_kacan_bas_kayda_katilir() {
        // Ilk andan kisik baslayip yukselen ses: canli algilama basi kacirir.
        let mut g = Gurultu(24);
        let mut ses = gurultu(500, 0.0005, &mut g);
        ses.extend(gurultu(100, 0.004, &mut g));
        for _ in 0..12 {
            ses.extend(konusma(60, 0.012, &mut g));
            ses.extend(gurultu(60, 0.0005, &mut g));
        }
        ses.extend(konusma(1000, 0.2, &mut g));
        let ms = basili_kayit(&ses).unwrap().len() / 16;
        assert!(ms >= 2400, "{ms}");
    }

    #[test]
    fn basili_tavani_eldekini_verir() {
        let mut g = Gurultu(25);
        let mut t = Toplayici::yeni(&Ayar::default());
        let mut sn = 0;
        let k = loop {
            sn += 1;
            assert!(sn <= 121, "tavan yok");
            match t.isle(&konusma(1000, 0.1, &mut g), true, &|_| {}) {
                Sonuc::Devam => {}
                Sonuc::Tamam(k) => break k,
                Sonuc::Yok => panic!("konusma kayboldu"),
            }
        };
        assert_eq!(sn, 120);
        assert!(k.len() > 16_000 * 118, "{}", k.len());
        // Tavan 90 sn'lik en uzun kayittan bagimsiz; konusma yoksa bos doner.
        let mut t = Toplayici::yeni(&Ayar::default());
        assert!(matches!(t.isle(&vec![0.0; 16_000 * 119], true, &|_| {}), Sonuc::Devam));
        assert!(matches!(t.isle(&vec![0.0; 16_000 * 2], true, &|_| {}), Sonuc::Yok));
    }

    #[test]
    fn kisa_tik_otomatik_bitise_doner() {
        let mut g = Gurultu(26);
        let mut t = Toplayici::yeni(&Ayar::default());
        assert!(matches!(t.isle(&gurultu(300, 0.001, &mut g), true, &|_| {}), Sonuc::Devam));
        let mut ses = konusma(1000, 0.1, &mut g);
        ses.extend(gurultu(1500, 0.001, &mut g));
        assert!(matches!(t.isle(&ses, false, &|_| {}), Sonuc::Tamam(_)));
    }

    #[test]
    fn komut_onizlemesi_erken_baslar_ve_devam_bildirilir() {
        let mut g = Gurultu(27);
        let mut ses = gurultu(1000, 0.0005, &mut g);
        ses.extend(konusma(750, 0.2, &mut g));
        ses.extend(gurultu(360, 0.0005, &mut g));
        ses.extend(konusma(750, 0.2, &mut g));
        ses.extend(gurultu(3000, 0.0005, &mut g));
        let mut t = Toplayici::yeni(&Ayar::default());
        t.duraklama = KOMUT_DURAKLAMA;
        let sayi = std::cell::Cell::new(0);
        let devam = std::cell::Cell::new(false);
        let Sonuc::Tamam(_) = t.isle(&ses, false, &|a| {
            if a.parca.is_some() {
                assert_eq!(a.sessiz, Duration::from_millis(280));
                sayi.set(sayi.get() + 1);
            } else if sayi.get() == 1 && a.sessiz.is_zero() {
                devam.set(true);
            }
        }) else { panic!("bitmedi") };
        assert_eq!(sayi.get(), 2);
        assert!(devam.get());
    }

    #[test]
    fn izleme_sikligi_seviyesi_ve_parcalari() {
        let mut g = Gurultu(27);
        let mut ses = gurultu(1000, 0.0005, &mut g);
        ses.extend(konusma(1500, 0.2, &mut g));
        ses.extend(gurultu(700, 0.0005, &mut g));
        ses.extend(konusma(1500, 0.2, &mut g));
        ses.extend(gurultu(3000, 0.0005, &mut g));
        let anlar = std::cell::RefCell::new(Vec::new());
        let parcalar = std::cell::RefCell::new(Vec::<f32>::new());
        let sayi = std::cell::Cell::new(0);
        let mut t = Toplayici::yeni(&Ayar::default());
        let Sonuc::Tamam(k) = t.isle(&ses, false, &|a| {
            anlar.borrow_mut().push((a.sure, a.seviye));
            if let Some(p) = a.parca {
                assert_eq!(a.sessiz, Duration::from_millis(400));
                assert!(rms(&p[p.len() - 16 * 200..]) < 0.001, "sozcuk ortasindan bolundu");
                parcalar.borrow_mut().extend_from_slice(p);
                sayi.set(sayi.get() + 1);
            }
        }) else {
            panic!("bitmedi")
        };
        let anlar = anlar.into_inner();
        assert_eq!(sayi.get(), 2);
        // Parcalar art arda kaydin kendisidir: ne kayip ne yineleme.
        let p = parcalar.into_inner();
        let ortak = p.len().min(k.len());
        assert!(ortak > 16 * 3900 && p[..ortak] == k[..ortak], "{} {}", p.len(), k.len());
        assert_eq!(anlar[5].0, Duration::ZERO, "konusmadan once sure islemez");
        assert!(anlar[5].1 < 0.1 && anlar[15].1 > 0.7, "{anlar:?}");
        assert!((50..=62).contains(&anlar.len()), "{}", anlar.len());
        assert!(anlar.windows(2).all(|w| w[0].0 <= w[1].0));
    }

    /// `sesli::ayni_soz` buna dayanir: tek solukta soylenen soz, bitmeden tam olarak onizlemeye verilir.
    #[test]
    fn tek_soluk_kaydin_tamami_onizlemede() {
        for sure in [700, 1500, 4000] {
            let mut g = Gurultu(33);
            let mut ses = gurultu(1000, 0.0005, &mut g);
            ses.extend(konusma(sure, 0.2, &mut g));
            ses.extend(gurultu(3000, 0.0005, &mut g));
            let parcalar = std::cell::RefCell::new(Vec::new());
            let mut t = Toplayici::yeni(&Ayar::default());
            let Sonuc::Tamam(k) = t.isle(&ses, false, &|a| parcalar.borrow_mut().extend(a.parca.map(<[f32]>::to_vec))) else { panic!("bitmedi") };
            let p = parcalar.into_inner();
            assert_eq!(p.len(), 1);
            assert!(p[0].starts_with(&k), "{sure}");
            assert_eq!(p[0].len() - k.len(), (DURAKSAMA_CERCEVE - KUYRUK_CERCEVE) * CERCEVE);
        }
    }

    /// Gercek model ile uctan uca: dosyadaki konusma mikrofondan geliyormus gibi islenir (bkz. tests/yazi.rs).
    #[test]
    fn dosyadan_dinleme_ve_onizleme() {
        let al = |ad| std::env::var_os(ad).map(std::path::PathBuf::from);
        let (Some(wav), Some(dll), Some(model)) = (al("AJAN_SES_DENEME"), al("AJAN_SES_DLL"), al("AJAN_WHISPER_MODEL"))
        else {
            return;
        };
        let b = std::fs::read(wav).unwrap();
        let veri = b.windows(4).position(|w| w == b"data").unwrap() + 8;
        let mut ses: Vec<f32> =
            b[veri..].as_chunks::<2>().0.iter().map(|c| i16::from_le_bytes(*c) as f32 / 32768.0).collect();
        let n = ses.len();
        ses.resize(n + 16 * 4000, 0.0);
        // Oda gurultusu.
        let mut g = Gurultu(31);
        ses.iter_mut().for_each(|x| *x += g.sonraki(0.004));
        let mut y = crate::yazi::Yazici::yukle(&dll, &model).unwrap();
        for basili in [false, true] {
            let parcalar = std::cell::RefCell::new(Vec::new());
            let mut t = Toplayici::yeni(&Ayar::default());
            let izle = |a: Anlik| parcalar.borrow_mut().extend(a.parca.map(<[f32]>::to_vec));
            let mut k = match t.isle(&ses, basili, &izle) {
                Sonuc::Tamam(k) => k,
                Sonuc::Devam => t.bitir().unwrap(),
                Sonuc::Yok => panic!("konusma bulunamadi"),
            };
            normalize_et(&mut k);
            println!("basili={basili}: {:.1} sn dosya, {:.1} sn kayit", n as f32 / HZ, k.len() as f32 / HZ);
            for p in parcalar.into_inner() {
                let bas = std::time::Instant::now();
                let m = y.yaziya(&p).unwrap();
                println!("  onizleme {:.1} sn, {} ms: {m}", p.len() as f32 / HZ, bas.elapsed().as_millis());
            }
            let bas = std::time::Instant::now();
            println!("  kesin {}", y.yaziya(&k).unwrap());
            println!("  {} ms", bas.elapsed().as_millis());
        }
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
