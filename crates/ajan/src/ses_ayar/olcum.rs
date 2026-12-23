//! Kaydedilen cumlelerle ses tanima ayarlarini olcer ve ancak belirgin, tutarli kazancta degistirir.
use super::SesAyari;
use guvenlik::fold;
use std::time::{Duration, Instant};

pub struct Cumle {
    pub metin: &'static str,
    /// Soylenirken onde olabilecek pencerenin temsili dugme ve menu adlari.
    pub ekran: &'static [&'static str],
}

const CAD: &[&str] = &[
    "Dosya", "Düzen", "Görünüm", "Ekle", "Araçlar", "Sketch", "Features", "Evaluate", "Line", "Circle", "Corner Rectangle",
    "Smart Dimension", "Extruded Boss/Base", "Extruded Cut", "Fillet", "Chamfer", "Ön Düzlem", "Üst Düzlem", "Sağ Düzlem", "Part1", "Exit Sketch",
];
const TARAYICI: &[&str] =
    &["Geri", "İleri", "Yenile", "Yeni sekme", "İndirilenler", "Yer işaretleri", "Geçmiş", "Uzantılar", "Ayarlar", "Oturum aç", "Paylaş"];
const EDITOR: &[&str] = &["Dosya", "Düzen", "Biçim", "Görünüm", "Yardım", "Kaydet", "Farklı kaydet", "Yazdır", "Kapat"];
const SOHBET: &[&str] = &["Sohbetler", "Yeni sohbet", "Durum", "Aramalar", "Topluluklar", "Arşivlenmiş", "Ayarlar", "Ekle", "Sesli mesaj"];

const fn c(metin: &'static str, ekran: &'static [&'static str]) -> Cumle {
    Cumle { metin, ekran }
}

/// Sozcukleri ses ipucuna eklenmez: eklenseydi olcum kendi kendini dogrulardi.
pub const CUMLELER: &[Cumle] = &[
    c("Not defterini aç.", EDITOR),
    c("Yeni sekme aç.", TARAYICI),
    c("Dosya menüsüne tıkla.", EDITOR),
    c("Sketch sekmesine tıkla.", CAD),
    c("Line aracını seç.", CAD),
    c("Ön düzlemi seç ve sketch aç.", CAD),
    c("Yeni bir part dosyası aç.", CAD),
    c("Smart Dimension'a tıkla.", CAD),
    c("Extruded Boss'u aç, derinliği otuz milimetre yap.", CAD),
    c("Yirmi beş milimetre çapında bir daire çiz.", CAD),
    c("Köşeleri beş milimetre yuvarla.", CAD),
    c("Kalınlığını on iki yap.", CAD),
    c("Sesi yüzde kırk yap.", &[]),
    c("Müziği duraklat.", &[]),
    c("WhatsApp'ta Ayşe'ye on dakikaya geliyorum yaz.", SOHBET),
    c("Mehmet'e toplantı yarın saat üçte diye mesaj at.", SOHBET),
    c("İndirilenler klasörünü aç.", TARAYICI),
    c("YouTube'da gitar dersi ara.", TARAYICI),
    c("Sayfayı aşağı kaydır.", TARAYICI),
    c("Bu pencereyi sola yasla.", EDITOR),
    c("Yirmi dakika sonra çayı hatırlat.", &[]),
    c("Bugün hava güzeldi, öğleden sonra biraz yürüdüm ve eve döndüm.", EDITOR),
    c("Raporun son bölümünü yarın akşama kadar bitirmem gerekiyor.", EDITOR),
    c("Geri al ve dosyayı kaydet.", EDITOR),
    c("Üst düzlemde bir circle çiz, sonra sketch'i kapat.", CAD),
];

/// Bundan az ornekle ayar secilmez.
pub const EN_AZ_ORNEK: usize = 12;

pub struct Ornek {
    pub metin: String,
    pub ekran: Vec<String>,
    pub pcm: Vec<f32>,
}

// ---------------------------------------------------------------------------
// Karsilastirma
// ---------------------------------------------------------------------------

fn birler(s: &str) -> Option<u32> {
    ["bir", "iki", "uc", "dort", "bes", "alti", "yedi", "sekiz", "dokuz"].iter().position(|x| *x == s).map(|i| i as u32 + 1)
}

fn onlar(s: &str) -> Option<u32> {
    ["on", "yirmi", "otuz", "kirk", "elli", "altmis", "yetmis", "seksen", "doksan"].iter().position(|x| *x == s).map(|i| (i as u32 + 1) * 10)
}

/// "üç" -> 3, "onbeş" -> 15, "yüz" -> 100
fn sayi(s: &str) -> Option<u32> {
    birler(s).or_else(|| onlar(s)).or(match s {
        "yuz" => Some(100),
        "bin" => Some(1000),
        _ => None,
    })
    .or_else(|| (2..s.len()).find_map(|i| Some(onlar(s.get(..i)?)? + birler(s.get(i..)?)?)))
}

/// Karsilastirilacak sozcukler: noktalama, buyuk harf ve sayinin yazilis bicimi fark sayilmaz.
pub fn sozcukler(metin: &str) -> Vec<String> {
    let f = fold(metin).replace('%', " yuzde ").replace(['\'', '’', '‘'], "");
    let mut v: Vec<String> = Vec::new();
    // Suren sayi ve son basamaginin degeri: "yüz yirmi beş" tek sayi, "iki üç" iki sayidir.
    let mut suren: Option<(u32, u32)> = None;
    for s in f.split(|c: char| !c.is_alphanumeric()).filter(|s| !s.is_empty()) {
        // "3'te" ile "üçte" aynidir.
        let ek = ["te", "ta", "de", "da"].iter().find_map(|e| s.strip_suffix(e)).filter(|k| sayi(k).is_some());
        let (sozu, ek) = ek.map_or((s, ""), |k| (k, &s[k.len()..]));
        if let Some(n) = sayi(sozu) {
            let basamak = if n % 10 != 0 { 1 } else { n.min(10).max(if n >= 100 { n } else { 0 }) };
            let birlesik = suren.and_then(|(t, son)| match n {
                1000 if t < 1000 => Some(t * n),
                100 if t < 10 => Some(t * n),
                _ if n < son => Some(t + n),
                _ => None,
            });
            if birlesik.is_some() {
                v.pop();
            }
            let n = birlesik.unwrap_or(n);
            v.push(n.to_string());
            suren = Some((n, basamak));
            if !ek.is_empty() {
                v.push(ek.into());
                suren = None;
            }
            continue;
        }
        suren = None;
        let rakam = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(0);
        if rakam > 0 {
            v.push(s[..rakam].into());
        }
        let kalan = &s[rakam..];
        v.push(if matches!(kalan, "milimetre" | "milim") { "mm".into() } else { kalan.into() });
    }
    v
}

/// Beklenen metne donmek icin degisecek, eklenecek ya da silinecek sozcuk sayisi.
pub fn sozcuk_hatasi(beklenen: &[String], duyulan: &[String]) -> u32 {
    let mut on: Vec<u32> = (0..=duyulan.len() as u32).collect();
    for (i, b) in beklenen.iter().enumerate() {
        let mut s = vec![i as u32 + 1];
        for (j, d) in duyulan.iter().enumerate() {
            s.push((on[j] + u32::from(b != d)).min(on[j + 1] + 1).min(s[j] + 1));
        }
        on = s;
    }
    on[duyulan.len()]
}

/// Cumlenin Ajan icin anlami: modelsiz taninan komut, degilse sozcukleri. Hicbir sey calistirmaz.
pub fn anlam(metin: &str) -> String {
    use crate::mesaj::Hedef;
    let duz = |s: &str| sozcukler(s).join(" ");
    if let Some(k) = crate::dogal::komut(metin) {
        return duz(&k);
    }
    if let Some(k) = crate::aninda::sinifla(metin) {
        return format!("{k:?}");
    }
    if let Some(is) = crate::mesaj::coz(metin) {
        let kime = match &is.hedef {
            Hedef::WhatsApp(ad) => fold(ad),
            Hedef::Uygulama(ad) => format!("={ad}"),
        };
        return format!("mesaj {kime}: {} {}", duz(&is.metin), is.gonder);
    }
    if let Some(is) = crate::hazir::coz(metin) {
        return duz(&format!("{is:?}"));
    }
    match komut::Parser::new().parse(metin, 0) {
        komut::Parsed::NotInstant => {}
        p => return duz(&format!("{p:?}")),
    }
    // Uretimde bozuk duyulan uygulama adi okunusundan bulunur.
    if crate::okunus::olabilir(metin) {
        if let Some(crate::okunus::Tahmin::Ac(ad)) = crate::okunus::uygulama(metin, &crate::aninda::okunuslar(), &[]) {
            if let Some(k) = crate::aninda::sinifla(&format!("{ad} aç")) {
                return format!("{k:?}");
            }
        }
    }
    duz(metin)
}

// ---------------------------------------------------------------------------
// Olcum ve secim
// ---------------------------------------------------------------------------

/// Bir ayarin butun orneklerdeki sonucu; siralar orneklerinki gibidir.
#[derive(Debug, Clone, Default)]
pub struct Olcum {
    pub duyulan: Vec<String>,
    pub hata: Vec<u32>,
    pub dogru: Vec<bool>,
    /// Bir cumlenin ortanca cevrilme suresi.
    pub sure: Duration,
}

impl Olcum {
    pub fn dogru_sayisi(&self) -> usize {
        self.dogru.iter().filter(|d| **d).count()
    }

    fn toplam_hata(&self) -> u32 {
        self.hata.iter().sum()
    }

    /// Tek ya da cift siradaki cumleler: (dogru, hata).
    fn yari(&self, k: usize) -> (usize, u32) {
        let sec = |i: &usize| i % 2 == k;
        let n = 0..self.hata.len();
        (n.clone().filter(sec).filter(|i| self.dogru[*i]).count(), n.filter(sec).map(|i| self.hata[i]).sum())
    }

    /// Kucuk olan iyidir.
    fn puan(&self) -> (usize, u32, Duration) {
        (self.hata.len() - self.dogru_sayisi(), self.toplam_hata(), self.sure)
    }

    fn yavaslatmaz(&self, eski: &Olcum) -> bool {
        self.sure <= eski.sure.mul_f32(1.3) + Duration::from_millis(50)
    }
}

/// Fark yalniz sans olsaydi en az bu kadar iyilesme olasiligi (isaret testi).
fn sans(iyi: usize, kotu: usize) -> f64 {
    let n = iyi + kotu;
    let (mut toplam, mut c) = (0.0, 1.0);
    for k in 0..=kotu {
        toplam += c;
        c = c * (n - k) as f64 / (k + 1) as f64;
    }
    toplam / 2f64.powi(n as i32)
}

/// Dokuz kadar aday denendigi icin biri sansla iyi gorunebilir. Esik, es degerli adaylarda yanlis secimi %5'in
/// altinda tutar (testte olculur); kazanc ayrica iki yarida da gorulmelidir.
const SANS_SINIRI: f64 = 0.016;

pub fn belirgin_iyi(yeni: &Olcum, eski: &Olcum) -> bool {
    let n = eski.hata.len();
    if n < EN_AZ_ORNEK || yeni.hata.len() != n || !yeni.yavaslatmaz(eski) {
        return false;
    }
    let iki_yari = (0..2).all(|k| {
        let ((yd, yh), (ed, eh)) = (yeni.yari(k), eski.yari(k));
        yh < eh && yd >= ed
    });
    let say = |f: &dyn Fn(u32, u32) -> bool| yeni.hata.iter().zip(&eski.hata).filter(|(y, e)| f(**y, **e)).count();
    let (iyi, kotu) = (say(&|y, e| y < e), say(&|y, e| y > e));
    let fark = eski.toplam_hata().saturating_sub(yeni.toplam_hata());
    iki_yari && fark * 5 >= eski.toplam_hata() && sans(iyi, kotu) <= SANS_SINIRI
}

/// Sesi verilen ayarla yaziya cevirir (sozluk duzeltmesi dahil).
pub type Cevir<'a> = &'a mut dyn FnMut(&SesAyari, &[f32]) -> Result<String, String>;

fn olc(a: &SesAyari, ornekler: &[Ornek], cevir: Cevir) -> Result<Olcum, String> {
    let mut o = Olcum::default();
    // Model yukleme ve ilk cevirinin isinmasi sureye katilmasin.
    if let Some(ilk) = ornekler.first() {
        cevir(a, &ilk.pcm)?;
    }
    let mut sureler = Vec::new();
    for x in ornekler {
        let bas = Instant::now();
        let m = cevir(a, &x.pcm)?;
        sureler.push(bas.elapsed());
        o.hata.push(sozcuk_hatasi(&sozcukler(&x.metin), &sozcukler(&m)));
        o.dogru.push(anlam(&x.metin) == anlam(&m));
        o.duyulan.push(m);
    }
    sureler.sort();
    o.sure = sureler.get(sureler.len() / 2).copied().unwrap_or_default();
    Ok(o)
}

/// Simdiki ayardan tek yonde ayrilan adaylar; her grup bir yondur.
fn adaylar(simdiki: &SesAyari, modeller: &[String], olculur: bool) -> Vec<Vec<SesAyari>> {
    let yap = |f: &dyn Fn(&mut SesAyari)| {
        let mut a = simdiki.clone();
        f(&mut a);
        a
    };
    let mut v = Vec::new();
    // Eski DLL'de isin sayisi secilemez, ipucu da kapatilamaz.
    if olculur {
        v.push([1, 3, 5].iter().filter(|n| **n != simdiki.isin).map(|n| yap(&|a| a.isin = *n)).collect());
    }
    v.push(vec![yap(&|a| a.gurultu = !a.gurultu)]);
    v.push(vec![yap(&|a| a.normalize = !a.normalize)]);
    v.push(
        super::IPUCU_BICIMLERI
            .iter()
            .filter(|b| **b != simdiki.ipucu && (olculur || **b != "yok"))
            .map(|b| yap(&|a| a.ipucu = b.to_string()))
            .collect(),
    );
    // Model en sona: degisince bellege yeniden yuklenir.
    v.push(modeller.iter().map(|m| yap(&|a| a.model = Some(m.clone()))).collect());
    v
}

/// Iki adayin `simdiki`den ayrildigi yonleri birlestirir.
fn birlestir(simdiki: &SesAyari, a: SesAyari, b: &SesAyari) -> SesAyari {
    fn sec<T: PartialEq + Clone>(s: &T, a: T, b: &T) -> T {
        if a == *s { b.clone() } else { a }
    }
    SesAyari {
        model: sec(&simdiki.model, a.model, &b.model),
        isin: sec(&simdiki.isin, a.isin, &b.isin),
        gurultu: sec(&simdiki.gurultu, a.gurultu, &b.gurultu),
        normalize: sec(&simdiki.normalize, a.normalize, &b.normalize),
        ipucu: sec(&simdiki.ipucu, a.ipucu, &b.ipucu),
    }
}

pub struct Karar {
    pub eski: Olcum,
    /// None: simdiki ayar kalir.
    pub yeni: Option<(SesAyari, Olcum)>,
}

/// `modeller`: simdikinden baska kurulu modeller. `ilerle(kacinci, toplam)`.
pub fn sec(
    simdiki: &SesAyari,
    modeller: &[String],
    olculur: &dyn Fn() -> bool,
    ornekler: &[Ornek],
    cevir: Cevir,
    ilerle: &dyn Fn(usize, usize),
) -> Result<Karar, String> {
    ilerle(1, 0);
    let eski = olc(simdiki, ornekler, cevir)?;
    // DLL ilk ceviride yuklenir; ne yapabildigi ancak simdi bilinir.
    let gruplar = adaylar(simdiki, modeller, olculur());
    let toplam = gruplar.iter().map(Vec::len).sum::<usize>() + 2;
    let mut olculen: Vec<(SesAyari, Olcum)> = Vec::new();
    let mut umutlu: Vec<SesAyari> = Vec::new();
    let mut sira = 1;
    for grup in gruplar {
        let bas = olculen.len();
        for a in grup {
            sira += 1;
            ilerle(sira, toplam);
            // Yuklenemeyen aday elenir; iptal ve simdiki ayarin hatasi yukari cikar.
            match olc(&a, ornekler, cevir) {
                Ok(o) => olculen.push((a, o)),
                Err(e) if e == super::BIRAKILDI => return Err(e),
                Err(_) => {}
            }
        }
        let en_iyi = olculen[bas..].iter().min_by_key(|(_, o)| o.puan());
        if let Some((a, _)) = en_iyi.filter(|(_, o)| o.toplam_hata() < eski.toplam_hata() && o.yavaslatmaz(&eski)) {
            umutlu.push(a.clone());
        }
    }
    // Tek basina az kazandiranlar birlikte belirgin olabilir.
    if umutlu.len() > 1 {
        ilerle(toplam, toplam);
        let hepsi = umutlu.iter().fold(simdiki.clone(), |t, a| birlestir(simdiki, t, a));
        match olc(&hepsi, ornekler, cevir) {
            Ok(o) => olculen.push((hepsi, o)),
            Err(e) if e == super::BIRAKILDI => return Err(e),
            Err(_) => {}
        }
    }
    let yeni = olculen.into_iter().filter(|(_, o)| belirgin_iyi(o, &eski)).min_by_key(|(_, o)| o.puan());
    Ok(Karar { eski, yeni })
}

// ---------------------------------------------------------------------------
// Ikinci cozucu: ekrana gore dinleme
// ---------------------------------------------------------------------------

/// Duyulan metni ekrandaki adlara bakarak duzeltir; dokunmayacaksa aynen doner.
pub type Cozucu = dyn Fn(&str, &[String]) -> String;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EkranSonucu {
    /// Yanlis anlasilacakken dogru anlasilan cumle.
    pub duzeltti: usize,
    /// Dogruyken bozulan cumle.
    pub bozdu: usize,
    /// Yanlisken baska bir yanlisa donen cumle.
    pub bosuna: usize,
}

impl EkranSonucu {
    pub fn acilsin(&self) -> bool {
        self.duzeltti >= 2 && self.duzeltti >= 4 * (self.bozdu + self.bosuna)
    }
}

/// `duyulan`: ayni siradaki orneklerin cevirisi. Cozucu acik ve kapaliyken anlasilanlar karsilastirilir.
pub fn ekran_olc(ornekler: &[Ornek], duyulan: &[String], coz: &Cozucu) -> EkranSonucu {
    let mut s = EkranSonucu::default();
    for (o, d) in ornekler.iter().zip(duyulan).filter(|(o, _)| !o.ekran.is_empty()) {
        let yeni = coz(d, &o.ekran);
        if yeni == *d {
            continue;
        }
        let beklenen = anlam(&o.metin);
        match (anlam(d) == beklenen, anlam(&yeni) == beklenen) {
            (false, true) => s.duzeltti += 1,
            (true, false) => s.bozdu += 1,
            (false, false) => s.bosuna += 1,
            (true, true) => {}
        }
    }
    s
}
