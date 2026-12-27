//! Canli konusmanin agzi: Claude'un cevabi akarken biten cumleler beklenmeden seslendirilir.
//! Surekli konusmada her cevap, tusla sorulunca yalniz o sorunun cevabi okunur; yazarak sorulan sessizdir.
use guvenlik::fold;
use ses::konus::Konusmaci;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

/// Bir cevapta sesli okunan en cok harf; gerisi ekranda kalir.
const EN_COK_HARF: usize = 600;
const GERISI: &str = "Gerisi ekranda.";

/// Bir turda nereye kadar okundugu.
#[derive(Default)]
struct Akis {
    /// Suren metin parcasinin okunmus basi.
    okunan: String,
    harf: usize,
    /// Kullanici susturdu ya da sinir doldu: bu turda bir sey okunmaz.
    kapali: bool,
    /// Canli modda araya girildi: suren parcanin gerisi okunmaz, sonraki parca okunur.
    araya: bool,
    /// Gecerli tur; eskisinden gec gelen metin okunmaz.
    no: u64,
    /// Turun kesin cevabi daha gelmedi.
    suren: bool,
    /// Turun kesin cevabi: ekrana da yazilinca yeniden okunmaz.
    son: Option<String>,
    /// Kullanici konusurken gelen duyurular.
    bekleyen: Vec<String>,
    dinleniyor: bool,
}

impl Akis {
    fn yeni_tur(&mut self, suren: bool) -> u64 {
        // `son` kalir: cevap bitip ekrana yazilmadan yeni istek geldiyse kesilen cevap bastan okunmasin.
        *self = Akis { no: self.no + 1, suren, son: self.son.take(), bekleyen: std::mem::take(&mut self.bekleyen), dinleniyor: self.dinleniyor, ..Akis::default() };
        self.no
    }

    /// `ham`: parcanin simdiye kadarki tamami. Yeni biten cumleler.
    fn akan(&mut self, ham: &str) -> Option<String> {
        if self.araya {
            return None;
        }
        let ham = ham.trim_start();
        let kalan = ham.strip_prefix(self.okunan.as_str())?;
        let son = cumle_sonu(kalan)?;
        let yeni = kalan[..son].to_string();
        self.okunan.push_str(&yeni);
        self.sinirla(&yeni)
    }

    /// Kesin cevap: akarken okunan yinelenmez.
    fn bitti(&mut self, metin: &str) -> Option<String> {
        let (metin, okunan) = (metin.trim(), std::mem::take(&mut self.okunan));
        // Kesilen cevabin gerisi susar; duzeltmeden sonra bambaska bir cevap geldiyse okunur.
        if std::mem::take(&mut self.araya) && metin.starts_with(okunan.trim_end()) {
            return None;
        }
        let kalan = metin.strip_prefix(okunan.trim_end()).unwrap_or(metin);
        self.sinirla(kalan)
    }

    fn sinirla(&mut self, ham: &str) -> Option<String> {
        let m = duz(ham);
        if self.kapali || !m.contains(char::is_alphanumeric) {
            return None;
        }
        let kalan = EN_COK_HARF - self.harf.min(EN_COK_HARF);
        self.harf += m.chars().count();
        if self.harf <= EN_COK_HARF {
            return Some(m);
        }
        self.kapali = true;
        // "1.299" ve "Dr. Ayşe" ortasindan kesilmez.
        let biter = |&(i, c): &(usize, char)| {
            let son = i + c.len_utf8();
            ".!?…".contains(c) && (son == m.len() || m[son..].starts_with(char::is_whitespace)) && !(c == '.' && kisaltma(&m[..i]))
        };
        let bas = m.char_indices().take(kalan).filter(biter).last().map_or("", |(i, c)| &m[..i + c.len_utf8()]);
        Some(format!("{bas} {GERISI}").trim_start().to_string())
    }
}

/// "Dr", "vb", "A": ardindaki nokta cumle bitirmez.
fn kisaltma(bas: &str) -> bool {
    const KISA: &[&str] = &["dr", "prof", "doc", "yrd", "av", "sn", "muh", "ogr", "gor", "vb", "vs", "orn", "bkz", "no", "tel", "mah", "cad", "ltd", "sti"];
    let w = bas.rsplit(|c: char| !c.is_alphanumeric()).next().unwrap_or_default();
    let mut harf = w.chars();
    harf.next().is_some_and(char::is_uppercase) && harf.next().is_none() || KISA.contains(&fold(w).as_str())
}

/// `m[i]` noktasi cumle bitirir mi? "3.5", "2. dosya", "a.pdf" ve "Dr. Ayşe" bitirmez.
pub fn nokta_biter(m: &str, i: usize) -> bool {
    m[i + 1..].starts_with(char::is_whitespace) && !m[..i].ends_with(|x: char| x.is_ascii_digit()) && !kisaltma(&m[..i])
}

/// Biten son cumlenin sonu (bayt). Metin suruyor olabilir: isaretten sonra bosluk gelmeden bitmis sayilmaz.
fn cumle_sonu(m: &str) -> Option<usize> {
    m.char_indices()
        .filter(|&(i, c)| match c {
            '\n' => true,
            '.' => nokta_biter(m, i),
            '!' | '?' | '…' => m[i + c.len_utf8()..].starts_with(char::is_whitespace),
            _ => false,
        })
        .last()
        .map(|(i, c)| i + c.len_utf8())
        .filter(|&i| m[..i].contains(char::is_alphanumeric))
}

/// "[ad](https://...)" yerine yalniz ad.
fn baglanti_adi(l: &str) -> String {
    let (mut c, mut kalan) = (String::new(), l);
    while let Some(orta) = kalan.find("](") {
        let (Some(bas), Some(son)) = (kalan[..orta].rfind('['), kalan[orta..].find(')')) else {
            c.push_str(&kalan[..orta + 2]);
            kalan = &kalan[orta + 2..];
            continue;
        };
        c.push_str(&kalan[..bas]);
        c.push_str(&kalan[bas + 1..orta]);
        kalan = &kalan[orta + son + 1..];
    }
    c + kalan
}

/// Isaretleme, adres ve simge okunmaz.
fn duz(m: &str) -> String {
    let v: Vec<String> = m
        .lines()
        .map(|l| {
            let mut l = l.trim();
            // "- madde" imdir, "-5 derece" eksi sayidir.
            while let Some(k) = l.strip_prefix(['-', '*', '•', '#', '>', ' ']) {
                if l.starts_with('-') && k.starts_with(|c: char| c.is_ascii_digit()) {
                    break;
                }
                l = k;
            }
            baglanti_adi(l)
                .split_whitespace()
                .map(|w| {
                    if w.contains("://") {
                        return "bağlantı".into();
                    }
                    // Dosya yolunun yalniz son parcasi okunur.
                    w.trim_end_matches('\\').rsplit('\\').next().unwrap_or(w).to_string()
                })
                .map(|w: String| {
                    w.chars()
                        .map(|c| match c {
                            '’' | '‘' => '\'',
                            '“' | '”' | '`' | '*' | '_' | '|' | '~' | '#' | '[' | ']' | '{' | '}' | '<' | '>' => ' ',
                            c if c.is_alphanumeric() || c.is_ascii_punctuation() || "…₺€°–—×".contains(c) => c,
                            _ => ' ',
                        })
                        .collect::<String>()
                })
                .collect::<Vec<_>>()
                .join(" ")
        })
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
        // Tablo ayraci ve cizgi satiri.
        .filter(|l| l.contains(char::is_alphanumeric))
        // Liste satirlari bitisik okunmasin.
        .map(|l| if l.ends_with(['.', '!', '?', ':', ',', ';', '…']) { l } else { l + "." })
        .collect();
    v.join(" ")
}

#[cfg(test)]
pub fn ilk_cumle_var(m: &str) -> bool {
    cumle_sonu(m).is_some()
}

#[derive(Default)]
pub struct Agiz {
    ses: Mutex<Option<Konusmaci>>,
    akis: Mutex<Akis>,
    /// Surekli konusma suruyor.
    acik: AtomicBool,
    /// Motor yukleniyor: ayni anda iki kez yuklenmesin.
    yukleme: Mutex<()>,
    /// Her kapanista artar: o sirada yuklenen motor sonradan yerlesmesin.
    kapanis: AtomicU64,
    mesgul: OnceLock<Arc<AtomicBool>>,
    /// Tusla sorulan is bir ozellige devredildi: siradaki istek de onun parcasidir.
    devir: AtomicBool,
    /// Tus icin acilan sesin son kullanildigi an.
    son: Mutex<Option<Instant>>,
    /// Hoparlore giden sozler; kesme `KES` olarak yazilir.
    #[cfg(test)]
    giden: Mutex<Vec<String>>,
}

fn kilit<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Agiz {
    /// Surekli konusma acildi. Ses motoru bulunamazsa cevaplar yalniz yazilir.
    pub fn ac(&self) {
        let a = crate::ayarlar::Ayarlar::yukle();
        if !a.sesli_cevap {
            return;
        }
        kilit(&self.akis).yeni_tur(false);
        self.motor_ac(&a, true);
    }

    /// Ses motoru yoksa yukler. Yuklenirken `ses` kilidi tutulmaz: tusa basan ya da "dur" diyen beklemesin.
    fn motor_ac(&self, a: &crate::ayarlar::Ayarlar, surekli: bool) {
        let _tek = kilit(&self.yukleme);
        let kapanis = self.kapanis.load(Ordering::SeqCst);
        let mut yeni = None;
        // Birim testi gercek sesi yuklemesin.
        if kilit(&self.ses).is_none() && !cfg!(test) {
            let yol = |s: &Option<String>| s.as_ref().map(std::path::PathBuf::from);
            match Konusmaci::yeni_secenekli(yol(&a.piper_exe).as_deref(), yol(&a.piper_model).as_deref(), a.piper_kullan) {
                Ok(k) => yeni = Some(k),
                Err(e) => return eprintln!("sesli cevap yok: {e}"),
            }
        }
        let mut ses = kilit(&self.ses);
        if self.kapanis.load(Ordering::SeqCst) != kapanis {
            drop(ses);
            return;
        }
        if yeni.is_some() {
            *ses = yeni;
        }
        // Yukleme gerekmediyse de motor bu arada kapanmis olabilir.
        if ses.is_some() {
            *kilit(&self.son) = Some(Instant::now());
            // Bayrak ile motor birlikte degisir.
            if surekli {
                self.acik.store(true, Ordering::SeqCst);
            }
        }
    }

    pub fn mesgulu_bagla(&self, m: Arc<AtomicBool>) {
        let _ = self.mesgul.set(m);
    }

    /// Kullanici tusa basip konusuyor: okunan cevap kesilir, ses o konusurken yuklenir.
    pub fn tusla_dinleniyor(self: &Arc<Self>) {
        self.sus();
        self.dinleniyor(true);
        let g = self.clone();
        let _ = std::thread::Builder::new().name("ses-hazirla".into()).spawn(move || {
            let a = crate::ayarlar::Ayarlar::yukle();
            if a.sesli_cevap {
                g.motor_ac(&a, false);
            }
        });
    }

    /// Cubuk yeni istege basladi. `sesli`: kullanici soyledi. Donen: bu istegin cevabi sesli okunur.
    pub fn istek_basladi(&self, sesli: bool, zamanli: bool) -> bool {
        // Araya giren zamanli is, devredilen isin hakkini yemez.
        let soylendi = !zamanli && (self.devir.swap(false, Ordering::SeqCst) || sesli);
        if !soylendi || self.acik_mi() {
            return soylendi;
        }
        let a = crate::ayarlar::Ayarlar::yukle();
        if a.sesli_cevap {
            self.motor_ac(&a, false);
        }
        a.sesli_cevap
    }

    /// Model, soylenen isi Ajan'in bir ozelligine verdi; onun sonucu da okunur.
    pub fn devret(&self, soylendi: bool) {
        self.devir.store(soylendi, Ordering::SeqCst);
    }

    /// Surekli konusmada her sonuc, baska zaman yalniz soylenerek sorulanin sonucu okunur.
    fn okunur(&self, soylendi: bool) -> bool {
        // Birim testinde motor yoktur.
        self.acik_mi() || soylendi && (cfg!(test) || kilit(&self.ses).is_some())
    }

    fn mesgul_mu(&self) -> bool {
        self.mesgul.get().is_some_and(|m| m.load(Ordering::SeqCst))
    }

    /// Tus icin acilan sesi bosta kalinca birakir; surekli konusmaninki onunla kapanir.
    pub fn uyut(&self, sinir: Option<Duration>) {
        let _eski = {
            let mut ses = kilit(&self.ses);
            let kullanimda = self.acik_mi() || self.mesgul_mu() || ses.as_ref().is_some_and(Konusmaci::konusuyor);
            let mut son = kilit(&self.son);
            if kullanimda {
                *son = Some(Instant::now());
                return;
            }
            if !sinir.is_some_and(|s| son.is_some_and(|t| t.elapsed() >= s)) {
                return;
            }
            ses.take()
        };
    }

    pub fn kapat(&self) {
        // Birakilinca soz kesilir.
        let k = {
            let mut ses = kilit(&self.ses);
            self.kapanis.fetch_add(1, Ordering::SeqCst);
            self.acik.store(false, Ordering::SeqCst);
            self.devir.store(false, Ordering::SeqCst);
            ses.take()
        };
        let mut a = kilit(&self.akis);
        a.yeni_tur(false);
        (a.dinleniyor, a.bekleyen, a.son) = (false, Vec::new(), None);
        drop(a);
        drop(k);
    }

    pub fn acik_mi(&self) -> bool {
        self.acik.load(Ordering::SeqCst)
    }

    /// Kullanici yeni bir sey istedi: eski cevap kesilir.
    pub fn yeni_tur(&self) {
        let mut a = kilit(&self.akis);
        a.yeni_tur(false);
        // Kilit birakilmadan kesilir: arada gelen duyuru ya da yeni tur yutulmasin.
        self.kes();
    }

    /// Kullanici araya girdi: bu cevabin gerisi de okunmaz.
    pub fn sus(&self) {
        let mut a = kilit(&self.akis);
        a.kapali = a.suren;
        self.kes();
    }

    /// Canli modda is surerken araya girildi: ses hemen kesilir ama tur surer; duzeltmeden sonraki sozler okunur.
    pub fn araya_gir(&self) {
        let mut a = kilit(&self.akis);
        a.araya = a.suren && !a.okunan.is_empty();
        self.kes();
    }

    /// Modelin cevabini okuyacak tur; ses kapaliysa None.
    pub fn tur(self: &Arc<Self>, soylendi: bool) -> Option<Sozcu> {
        self.okunur(soylendi).then(|| Sozcu { no: kilit(&self.akis).yeni_tur(true), agiz: self.clone() })
    }

    /// Kullanici konusuyor mu? O sirada duyuru okunmaz: hoparlordeki ses sozunu bozardi.
    pub fn dinleniyor(&self, on: bool) {
        let mut a = kilit(&self.akis);
        a.dinleniyor = on;
        if !on {
            for m in std::mem::take(&mut a.bekleyen) {
                self.soyle(Some(m));
            }
        }
    }

    fn kes(&self) {
        #[cfg(test)]
        kilit(&self.giden).push(testler::KES.into());
        if let Some(k) = kilit(&self.ses).as_ref() {
            k.sus();
        }
    }

    /// Ekranda gosterilen her sonuc: komut cevabi, hatirlatici, izleme haberi. Suren cevaba dokunmaz.
    pub fn duyuru(&self, metin: &str, soylendi: bool) {
        if !self.okunur(soylendi) {
            return;
        }
        let mut a = kilit(&self.akis);
        if a.son.take_if(|s| s == metin).is_some() {
            return;
        }
        let m = Akis::default().bitti(metin);
        if a.dinleniyor {
            a.bekleyen.extend(m);
        } else {
            self.soyle(m);
        }
    }

    fn soyle(&self, m: Option<String>) {
        #[cfg(test)]
        kilit(&self.giden).extend(m.clone());
        if let (Some(m), Some(k)) = (m, kilit(&self.ses).as_ref()) {
            k.ekle(&m);
        }
    }
}

/// Bir model turunun sesi. Arada baska istek geldiyse hicbir sey okumaz.
pub struct Sozcu {
    agiz: Arc<Agiz>,
    no: u64,
}

impl Sozcu {
    #[cfg(test)]
    pub fn sessiz() -> Self {
        Sozcu { agiz: Arc::default(), no: 0 }
    }

    fn turda(&self, f: impl FnOnce(&mut Akis) -> Option<String>) {
        let mut a = kilit(&self.agiz.akis);
        if a.no == self.no {
            let m = f(&mut a);
            self.agiz.soyle(m);
        }
    }

    /// Claude yeni bir metin parcasina basladi.
    pub fn parca_basi(&self) {
        self.turda(|a| {
            a.okunan.clear();
            a.araya = false;
            None
        });
    }

    pub fn akan(&self, ham: &str) {
        self.turda(|a| a.akan(ham));
    }

    /// Kesin cevap; ardindan ekrana yazilmasi yinelenmez.
    pub fn bitti(&self, metin: &str) {
        self.turda(|a| {
            let m = a.bitti(metin);
            (a.suren, a.kapali, a.son) = (false, false, Some(metin.to_string()));
            m
        });
    }
}

/// Duraksamada soz bitmis sayilabilir mi: fiille, soru ekiyle ya da kisa cevapla biten tam cumle.
/// Emin olunmayan cumlede her zamanki sessizlik beklenir.
pub fn bitmis_mi(metin: &str) -> bool {
    const SON: &[&str] = &[
        "ac", "acar", "acsana", "kapat", "kapatir", "kapatsana", "durdur", "duraklat", "oynat", "baslat", "devam", "cal", "sustur", "kis", "yukselt",
        "azalt", "artir", "goster", "gec", "git", "gir", "don", "tikla", "bas", "sec", "sil", "kaydet", "yenile", "indir", "kaydir", "buyut", "kucult",
        "oku", "ozetle", "cevir", "anlat", "acikla", "hesapla", "bul", "ara", "soyle", "misin", "musun", "nedir", "neymis", "nerede", "nasil", "kac", "kim",
        "neden", "niye", "mi", "mu", "var", "yok", "evet", "hayir", "olur", "olmaz", "tamam", "vazgec", "gerek", "tesekkurler", "sagol",
    ];
    let f = fold(metin);
    let v: Vec<&str> = f.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let Some(son) = v.last() else { return false };
    // Tek basina soru sozcugu cumlenin basidir: "Neden ... bilgisayarım yavaşladı?"
    if v.len() == 1 && matches!(*son, "nerede" | "nasil" | "kac" | "kim" | "neden" | "niye") {
        return false;
    }
    SON.contains(son) && !crate::sesli::devam_bekler(metin)
}

/// "/seslicevap ac|kapat"; bossa durumu soyler.
pub fn ayar_komutu(arg: &str) -> String {
    use crate::ayarlar::Ayarlar;
    let acik = match fold(arg).as_str() {
        "ac" => true,
        "kapat" => false,
        _ => return format!("Sesli cevap {}.", if Ayarlar::yukle().sesli_cevap { "açık" } else { "kapalı" }),
    };
    match Ayarlar::yol().map(|p| Ayarlar::alanlari_kaydet(&p, &[("sesli_cevap", acik.into())])) {
        Some(Ok(())) if acik => "Sesli cevap açıldı: konuşarak sorduklarını sesli cevaplarım.".into(),
        Some(Ok(())) => "Sesli cevap kapatıldı; cevapları yalnız yazarım.".into(),
        Some(Err(e)) => format!("Ayar kaydedilemedi: {e}"),
        None => "Ayar dosyası bulunamadı.".into(),
    }
}

#[cfg(test)]
mod testler {
    use super::*;
    pub const KES: &str = "<kes>";

    #[test]
    fn biten_cumle_beklenmeden_okunur_ve_yinelenmez() {
        let mut a = Akis::default();
        assert_eq!(a.akan("Yarın yağ"), None);
        assert_eq!(a.akan("Yarın yağmurlu."), None, "ardı gelebilir: 3.5");
        assert_eq!(a.akan("Yarın yağmurlu. Sıcaklık 8.5 derece"), Some("Yarın yağmurlu.".into()));
        assert_eq!(a.akan("Yarın yağmurlu. Sıcaklık 8.5 derece, şemsiye al"), None);
        assert_eq!(a.bitti("Yarın yağmurlu. Sıcaklık 8.5 derece, şemsiye al."), Some("Sıcaklık 8.5 derece, şemsiye al.".into()));
        // Tamami akarken okunduysa kesin cevap susar.
        let mut a = Akis::default();
        assert_eq!(a.akan("Açtım. "), Some("Açtım.".into()));
        assert_eq!(a.bitti("Açtım."), None);
        // Akandan farkli sonuc bastan okunur.
        let mut a = Akis::default();
        a.akan("Bakıyorum. ");
        assert_eq!(a.bitti("Video açıldı."), Some("Video açıldı.".into()));
    }

    #[test]
    fn susturulan_cevabin_gerisi_okunmaz() {
        let mut a = Akis::default();
        a.akan("Bir. İki");
        a.kapali = true;
        assert_eq!(a.akan("Bir. İki. Üç"), None);
        assert_eq!(a.bitti("Bir. İki. Üç."), None);
    }

    /// Hatirlatici suren cevabi basa sarmaz, susturmayi kaldirmaz; eski turun gec sozu okunmaz.
    #[test]
    fn duyuru_ve_eski_tur_karismaz() {
        let g = Arc::new(Agiz::default());
        g.acik.store(true, Ordering::SeqCst);
        let t = g.tur(false).unwrap();
        t.akan("Bir. İki");
        g.duyuru("Çay hazır", false);
        assert_eq!(kilit(&g.akis).okunan, "Bir.");
        g.sus();
        g.duyuru("Çay hazır", false);
        assert!(kilit(&g.akis).kapali);
        t.bitti("Bir. İki.");
        g.duyuru("Bir. İki.", false);
        assert_eq!(kilit(&g.akis).son, None, "ekrana yazilan cevap ikinci kez okunmaz");
        // Bitmis cevabi susturmak sonrakini susturmaz.
        g.sus();
        assert!(!kilit(&g.akis).kapali);
        let yeni = g.tur(false).unwrap();
        t.akan("Eski. x");
        assert_eq!(kilit(&g.akis).okunan, "");
        yeni.akan("Yeni. x");
        assert_eq!(kilit(&g.akis).okunan, "Yeni.");
        // Kullanici konusurken gelen duyuru bekler.
        g.dinleniyor(true);
        g.duyuru("Su kaynadı", false);
        assert_eq!(kilit(&g.akis).bekleyen, ["Su kaynadı."]);
        g.dinleniyor(false);
        assert!(kilit(&g.akis).bekleyen.is_empty());
    }

    /// Soylenerek sorulanin cevabi okunur; yazilanin, hatirlaticinin ve zamanli isin okunmaz. Isler karisinca da.
    #[test]
    fn soylenen_okunur_yazilan_okunmaz() {
        let g = Arc::new(Agiz::default());
        let giden = |g: &Agiz| std::mem::take(&mut *kilit(&g.giden)).into_iter().filter(|m| m != KES).collect::<Vec<_>>();
        assert!(g.istek_basladi(true, false));
        assert!(!g.istek_basladi(false, false) && !g.istek_basladi(true, true));
        // Yazilan uzun is surerken soylenen is baslar ve once biter.
        g.duyuru("Sesi kıstım.", true);
        g.duyuru("Yazılı iş bitti.", false);
        assert!(g.tur(false).is_none());
        // Arka plandaki ozetin sonucu, araya baska istek girse de okunur.
        g.duyuru("Sayfa futbolu anlatıyor.", true);
        assert_eq!(giden(&g), ["Sesi kıstım.", "Sayfa futbolu anlatıyor."]);
        let t = g.tur(true).unwrap();
        t.akan("Gök mavi. Çünkü");
        t.bitti("Gök mavi. Çünkü ışık saçılır.");
        g.duyuru("Gök mavi. Çünkü ışık saçılır.", true);
        assert_eq!(giden(&g), ["Gök mavi.", "Çünkü ışık saçılır."]);
        // Devir bir kez gecer, araya giren zamanli is onu yemez.
        g.devret(true);
        assert!(!g.istek_basladi(false, true));
        assert!(g.istek_basladi(false, false));
        assert!(!g.istek_basladi(false, false));
        g.devret(false);
        assert!(!g.istek_basladi(false, false));
        // Yeniden tusa basinca suren cevabin gerisi okunmaz.
        let t = g.tur(true).unwrap();
        g.sus();
        g.dinleniyor(true);
        t.bitti("Eski cevap.");
        g.dinleniyor(false);
        assert!(giden(&g).is_empty());
    }

    #[test]
    fn uzun_cevap_sinirda_biter() {
        let mut a = Akis::default();
        let m = "Bu cümle otuz harften uzundur. ".repeat(40);
        let s = a.bitti(&m).unwrap();
        assert!(s.ends_with(&format!(". {GERISI}")) && s.chars().count() < EN_COK_HARF + 30, "{s}");
        assert_eq!(a.akan("Daha var. x"), None);
    }

    #[test]
    fn isaretler_okunmaz() {
        assert_eq!(duz("## Sonuç\n- **Dosya** hazır 🎉\n- `a.pdf`: https://x.com/a?b=1"), "Sonuç. Dosya hazır. a.pdf : bağlantı.");
        assert_eq!(duz("“Ahmet’e” yazdım."), "Ahmet'e yazdım.");
        assert_eq!(duz("[Resmi site](https://x.com/a) ve [öbürü](https://y.com) açık."), "Resmi site ve öbürü açık.");
        assert_eq!(duz("| Ad | Not |\n|---|---|\n| Ali | 5 |"), "Ad Not. Ali 5.");
        assert_eq!(duz(r"C:\Users\ali\rapor.pdf dosyasını açtım."), "rapor.pdf dosyasını açtım.");
        assert_eq!(duz("Liste [1] (ilk) ve a[0](x"), "Liste 1 (ilk) ve a 0 (x.");
        assert_eq!(cumle_sonu("1. Dosyayı aç"), None);
        assert_eq!(Akis::default().akan("***\n"), None);
    }

    #[test]
    fn satir_basindaki_eksi_korunur() {
        for (ham, beklenen) in [
            ("-5 derece", "-5 derece."),
            ("  -5 derece.", "-5 derece."),
            ("- -5 derece", "-5 derece."),
            ("- 5 derece", "5 derece."),
            ("-Süt al", "Süt al."),
            ("-- not", "not."),
            ("a](b ve [Resmi site](https://x.com/a)", "a (b ve Resmi site."),
            ("Hava:\n-12,5 derece\n- 3 yumurta", "Hava: -12,5 derece. 3 yumurta."),
        ] {
            assert_eq!(duz(ham), beklenen, "{ham}");
        }
    }

    #[test]
    fn bitmis_soz_taninir() {
        for m in ["Müziği durdur.", "YouTube'da lofi aç", "Saat kaç?", "Evet.", "Bunu açar mısın", "Yarın hava nasıl?"] {
            assert!(bitmis_mi(m), "{m}");
        }
        for m in ["Chrome'u aç ve", "Şunu", "Ahmet'e şunu yaz", "YouTube'da", "", "Yarın sabah", "Google'da ara", "Ahmet'e mesaj at", "Neden", "Nasıl?", "Kim"] {
            assert!(!bitmis_mi(m), "{m}");
        }
    }

    /// Sabit tohumlu (xorshift): dusen deneme yinelenebilsin.
    struct Zar(u64);
    impl Zar {
        fn at(&mut self, n: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 % n as u64) as usize
        }
    }

    const METINLER: &[&str] = &[
        "Yarın yağmurlu. Sıcaklık 8.5 derece. Şemsiye al!",
        "Dr. Ayşe Yılmaz saat 14.30'da bekliyor. Prof. Kaya gelmeyecek. Randevu 3. katta.",
        "Şunları buldum:\n- rapor.pdf (2.4 MB)\n- ödev 3.docx\n1. Aç\n2. Sil\n\nHangisi?",
        "Harika 🎉🎉! Bitti 👩‍💻. Şimdi… ne yapalım? Olur mu?! Tamam.",
        "Bak: https://x.com/a?b=1. Sonra C:\\Dosya\\a.txt yolunu aç. İşte `let x = 1.5;` kodu.",
        "```rust\nlet a = b.c();\n```\nBu kod çalışır. **Kalın.** Sonra _eğik_ yazı.",
        "\n\n  Baştaki boşluk. \r\nSatır sonu\r\nİğdır'ın İLÇESİ. I ve ı ayrı.   Son",
        "Fiyat 1.299,50 TL. Eski fiyat 2.000 TL. İndirim %35! Kargo bedava…  Alayım mı?",
        "Elma, armut vb. meyveler var. A. Yılmaz ile B. Kaya aradı. Yıl 2024. Bitti.",
        "Tek satır, noktasız metin",
        "Aç. Aç. Aç. Aç.",
        "...",
        "",
    ];

    /// Isaret ve bosluk disinda okunanlar.
    fn sozler(m: &str) -> Vec<String> {
        m.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(String::from).collect()
    }

    /// `noktalar`: akan metnin geldigi bayt sinirlari.
    fn parcali(m: &str, noktalar: &[usize]) -> Vec<String> {
        let mut a = Akis::default();
        let mut v: Vec<String> = noktalar.iter().filter_map(|&i| a.akan(&m[..i])).collect();
        v.extend(a.bitti(m));
        v
    }

    #[test]
    fn nereden_bolunurse_bolunsun_her_soz_bir_kez_okunur() {
        let mut z = Zar(0x9E37_79B9_7F4A_7C15);
        for m in METINLER {
            let sinir: Vec<usize> = m.char_indices().map(|(i, _)| i).chain([m.len()]).collect();
            let tam = sozler(&duz(m));
            for &i in &sinir {
                assert_eq!(sozler(&parcali(m, &[i]).join(" ")), tam, "{m:?} {i}");
            }
            for _ in 0..400 {
                let mut n: Vec<usize> = (0..z.at(12)).map(|_| sinir[z.at(sinir.len())]).collect();
                n.sort();
                let v = parcali(m, &n);
                assert_eq!(sozler(&v.join(" ")), tam, "{m:?} {n:?} {v:?}");
            }
            // Harf harf.
            assert_eq!(sozler(&parcali(m, &sinir).join(" ")), tam, "{m:?}");
        }
    }

    /// Rastgele kurulmus metinlerde de ayni; okunan her parca tam cumledir.
    #[test]
    fn uretilen_metinler_eksiksiz_okunur() {
        const S: &[&str] = &[
            "Merhaba", "İyi", "3.5", "1.299", "Dr.", "vb.", "a.pdf", "🎉", "—", "olur", "**kalın**", "https://a.b/c?d", "5.", "-", "\"tamam\"", "Ş.", "ve", "%20", "x_y",
        ];
        const A: &[&str] = &[" ", " ", " ", ". ", "! ", "? ", "… ", ".\n", "\n", "\n\n- ", ", ", ".\r\n", "?! "];
        let mut z = Zar(42);
        for t in 0..3000 {
            let m: String = (0..1 + z.at(25)).map(|_| format!("{}{}", S[z.at(S.len())], A[z.at(A.len())])).collect();
            let sinir: Vec<usize> = m.char_indices().map(|(i, _)| i).chain([m.len()]).collect();
            let mut n: Vec<usize> = (0..z.at(20)).map(|_| sinir[z.at(sinir.len())]).collect();
            n.sort();
            let mut a = Akis::default();
            let mut v = vec![];
            for &i in &n {
                if let Some(p) = a.akan(&m[..i]) {
                    assert!(p.ends_with(['.', '!', '?', '…', ',', ':', ';']), "{t} {m:?}: {p:?}");
                    v.push(p);
                }
            }
            v.extend(a.bitti(&m));
            assert_eq!(sozler(&v.join(" ")), sozler(&duz(&m)), "{t} {m:?} {n:?} {v:?}");
        }
    }

    #[test]
    fn kisaltma_cumle_bitirmez() {
        for m in ["Dr. Ayşe", "Bugün Prof. Kaya", "elma, armut vb. şeyler", "Örn. bu", "A. Yılmaz", "3. kat", "Fiyat 1.299 TL", "Bkz. sayfa", "M.Ö. dönem", "a.pdf hazır", "Bitti."] {
            assert_eq!(cumle_sonu(m), None, "{m}");
        }
        for (m, s) in [("Açtım. Dr. Ayşe", "Açtım."), ("Bitti! Sonra", "Bitti!"), ("Yazdı mı? 3. kat", "Yazdı mı?"), ("Bekle… x", "Bekle…"), ("Gel.\tSonra", "Gel."), ("bir\niki", "bir\n")] {
            assert_eq!(cumle_sonu(m).map(|i| &m[..i]), Some(s), "{m}");
        }
    }

    /// Sinir sayinin ya da kisaltmanin ortasina denk gelse de yarim sayi okunmaz; "gerisi" bir kez soylenir.
    #[test]
    fn sinir_sayiyi_ve_kisaltmayi_bolmez() {
        for (bas, son) in [("Fiyatlar sırayla geliyor", "1.299 TL oldu"), ("Bunu soran", "Dr. Ayşe hanımdı"), ("Dosyanın adı", "rapor.pdf imiş")] {
            for n in 0..80 {
                let m = format!("{}{} {son} ve devamı uzun uzun sürüyor. {}", "Bu cümle bitti. ".repeat(34), "x".repeat(n), "Son cümle budur. ".repeat(12));
                let mut a = Akis::default();
                let s = a.bitti(&m.replace("Bu cümle bitti. x", &format!("Bu cümle bitti. {bas} x"))).unwrap();
                assert!(s.ends_with(&format!(". {GERISI}")) && s.matches(GERISI).count() == 1, "{s}");
                let once = s.trim_end_matches(GERISI).trim_end();
                assert!(["bitti.", "sürüyor.", "budur."].iter().any(|x| once.ends_with(x)), "{n}: …{}", &once[once.len().saturating_sub(40)..]);
                assert_eq!(a.bitti("Bir şey daha."), None);
            }
        }
        // Sayiyla biten satirlar da okunur.
        let s = Akis::default().bitti(&"- Elma 5\n".repeat(120)).unwrap();
        assert!(s.starts_with("Elma 5. Elma 5.") && s.ends_with(&format!("5. {GERISI}")), "{s}");
    }

    #[test]
    fn uzun_akis_parcali_gelse_de_sinirda_durur() {
        let m = "Fiyat 1.299 TL oldu. Dr. Ayşe aradı. ".repeat(60);
        let mut z = Zar(7);
        for _ in 0..200 {
            let mut n: Vec<usize> = (0..30).map(|_| z.at(m.len())).map(|i| (0..=i).rev().find(|&i| m.is_char_boundary(i)).unwrap()).collect();
            n.sort();
            let v = parcali(&m, &n);
            let s = v.join(" ");
            assert_eq!(s.matches(GERISI).count(), 1, "{s}");
            let once = s.trim_end_matches(GERISI).trim_end();
            assert!(m.starts_with(once) && once.chars().count() <= EN_COK_HARF && (once.ends_with("oldu.") || once.ends_with("aradı.")), "{s}");
        }
    }

    fn acik_agiz() -> Arc<Agiz> {
        let g = Arc::new(Agiz::default());
        g.acik.store(true, Ordering::SeqCst);
        g
    }

    /// Arac cagrisiyla bolunen cevapta her parca bir kez okunur; ekrana yazilan yinelenmez.
    #[test]
    fn parcali_tur_ve_ekrana_yazma() {
        let g = acik_agiz();
        let t = g.tur(false).unwrap();
        t.akan("Bakıyorum. Şim");
        t.parca_basi();
        t.akan("Buldum. Aç");
        t.akan("Buldum. Açtım.");
        t.bitti("Buldum. Açtım.");
        g.duyuru("Buldum. Açtım.", false);
        assert_eq!(*kilit(&g.giden), ["Bakıyorum.", "Buldum.", "Açtım."]);
        // Ayni cumle sonradan yeniden haber verilirse okunur.
        g.duyuru("Buldum. Açtım.", false);
        assert_eq!(kilit(&g.giden).len(), 4);
    }

    /// Canli modda araya girince yalniz suren soz kesilir; duzeltmenin cevabi okunur.
    #[test]
    fn araya_girince_tur_surer() {
        let g = acik_agiz();
        let t = g.tur(false).unwrap();
        t.akan("Soldakini açıyorum. Son");
        g.araya_gir();
        t.akan("Soldakini açıyorum. Sonra kapatırım. x");
        t.parca_basi();
        t.akan("Sağdakini açtım. x");
        assert_eq!(*kilit(&g.giden), ["Soldakini açıyorum.", KES, "Sağdakini açtım."]);
        // Ayni cevabin gerisi susar, baska cevap okunur.
        for (son, okunur) in [("Bir oldu. İki oldu.", false), ("Yeni cevap.", true)] {
            let t = g.tur(false).unwrap();
            t.akan("Bir oldu. x");
            g.araya_gir();
            t.bitti(son);
            assert_eq!(kilit(&g.giden).last().unwrap() != KES, okunur, "{son}");
        }
        // "Sus" butun turu susturur.
        let t = g.tur(false).unwrap();
        t.akan("Üç oldu. x");
        g.sus();
        t.parca_basi();
        t.akan("Dört oldu. x");
        assert_eq!(kilit(&g.giden).last().unwrap(), KES);
    }

    /// Cevap bitip ekrana yazilmadan kullanici yeni bir sey istedi: kesilen cevap bastan okunmaz.
    #[test]
    fn kesilen_cevap_ekrana_yazilinca_bastan_okunmaz() {
        let g = acik_agiz();
        let t = g.tur(false).unwrap();
        t.bitti("Uzun cevap burada.");
        g.yeni_tur();
        g.duyuru("Uzun cevap burada.", false);
        assert_eq!(*kilit(&g.giden), ["Uzun cevap burada.", KES]);
        g.duyuru("Çay hazır.", false);
        assert_eq!(kilit(&g.giden).last().unwrap(), "Çay hazır.");
        // Kapatilip acilinca eski cevap hatirlanmaz.
        g.tur(false).unwrap().bitti("Tamam oldu.");
        g.kapat();
        g.acik.store(true, Ordering::SeqCst);
        g.duyuru("Tamam oldu.", false);
        assert_eq!(kilit(&g.giden).last().unwrap(), "Tamam oldu.");
    }

    /// Kesme, araya giren duyuruyu yutmasin: ikisi ayni kilitte yapilir.
    #[test]
    fn susturma_boluk_porcuk_olmaz() {
        for f in [Agiz::sus as fn(&Agiz), Agiz::yeni_tur] {
            let g = acik_agiz();
            let ses = kilit(&g.ses);
            std::thread::scope(|s| {
                s.spawn(|| f(&g));
                std::thread::sleep(std::time::Duration::from_millis(80));
                let arada = g.akis.try_lock().is_ok();
                drop(ses);
                assert!(!arada, "kesme bitmeden baska soz siraya girebiliyor");
            });
        }
    }

    #[test]
    fn kapaliyken_ses_ve_bekleyen_kalmaz() {
        let g = Arc::new(Agiz::default());
        assert!(g.tur(false).is_none());
        g.duyuru("Merhaba", false);
        g.acik.store(true, Ordering::SeqCst);
        let t = g.tur(false).unwrap();
        g.dinleniyor(true);
        g.duyuru("Çay hazır", false);
        g.kapat();
        g.dinleniyor(false);
        t.akan("Geç gelen. x");
        t.bitti("Geç gelen. x");
        g.duyuru("Geç gelen. x", false);
        assert!(kilit(&g.giden).is_empty(), "{:?}", kilit(&g.giden));
    }

    /// Kullanici konusurken gelen duyurular yeni istekten sonra da sirasiyla ve birer kez okunur.
    #[test]
    fn bekleyen_duyurular_kaybolmaz() {
        let g = acik_agiz();
        g.dinleniyor(true);
        g.duyuru("Bir oldu.", false);
        g.duyuru("İki oldu.", false);
        g.yeni_tur();
        g.dinleniyor(true);
        g.duyuru("Üç oldu.", false);
        g.dinleniyor(false);
        g.dinleniyor(false);
        assert_eq!(*kilit(&g.giden), [KES, "Bir oldu.", "İki oldu.", "Üç oldu."]);
    }

    /// Turlar, duyurular, susturma ve dinleme ayni anda: kilitlenme yok, hicbir soz iki kez okunmaz,
    /// hicbir duyuru kaybolmaz, yeni tur basladiktan sonra eskisi konusmaz.
    #[test]
    fn yarislarda_soz_yinelenmez_ve_kaybolmaz() {
        const TUR: usize = 60;
        const DUYURU: usize = 150;
        for deneme in 0..8u64 {
            let g = acik_agiz();
            let bitti = AtomicBool::new(false);
            std::thread::scope(|s| {
                let (g, bitti) = (&g, &bitti);
                let turlar: Vec<_> = (0..2)
                    .map(|k| {
                        s.spawn(move || {
                            let mut z = Zar(deneme * 97 + k + 1);
                            for n in 0..TUR {
                                let m: String = (0..6).map(|c| format!("Tur{k}x{n}c{c} bitti. ")).collect();
                                let t = g.tur(false).unwrap();
                                let mut i = 0;
                                while i < m.len() {
                                    i = (i + 1 + z.at(30)).min(m.len());
                                    t.akan(&m[..i]);
                                }
                                t.bitti(m.trim());
                            }
                        })
                    })
                    .collect();
                let duyuran = s.spawn(move || (0..DUYURU).for_each(|n| g.duyuru(&format!("Duyuru{n} geldi."), false)));
                s.spawn(move || {
                    let mut z = Zar(deneme + 1000);
                    while !bitti.load(Ordering::SeqCst) {
                        match z.at(4) {
                            0 => g.sus(),
                            1 => g.yeni_tur(),
                            n => g.dinleniyor(n == 2),
                        }
                    }
                });
                for t in turlar {
                    t.join().unwrap();
                }
                duyuran.join().unwrap();
                bitti.store(true, Ordering::SeqCst);
            });
            g.dinleniyor(false);
            let v = kilit(&g.giden).clone();
            let hepsi: Vec<String> = v.iter().flat_map(|m| sozler(m)).filter(|w| w.starts_with("Tur") || w.starts_with("Duyuru")).collect();
            let tek: std::collections::HashSet<&String> = hepsi.iter().collect();
            assert_eq!(tek.len(), hepsi.len(), "yinelenen soz var");
            let d: Vec<&String> = hepsi.iter().filter(|w| w.starts_with("Duyuru")).collect();
            assert_eq!(d, (0..DUYURU).map(|n| format!("Duyuru{n}")).collect::<Vec<_>>().iter().collect::<Vec<_>>());
            for k in 0..2 {
                let sira: Vec<(usize, usize)> = hepsi
                    .iter()
                    .filter_map(|w| w.strip_prefix(&format!("Tur{k}x"))?.split_once('c').map(|(n, c)| (n.parse().unwrap(), c.parse().unwrap())))
                    .collect();
                assert!(sira.is_sorted(), "sira bozuldu: {sira:?}");
            }
        }
    }

    #[test]
    fn bitmis_soz_zor_ornekler() {
        for m in ["SESİ KIS", "Pencereyi KÜÇÜLT!", "İndir", "Hayır.", "Bugün günlerden ne, saat kaç", "Şarkıyı geç", "Işığı aç", "Vazgeç…"] {
            assert!(bitmis_mi(m), "{m}");
        }
        for m in ["Müziği aç ama", "Dosyayı aç,", "Not al:", "...", "🎉", "Hatay", "Ahmet'e şöyle yaz", "WhatsApp'tan anneme mesaj gönder", "Varan", "Bunu ve"] {
            assert!(!bitmis_mi(m), "{m}");
        }
    }

    #[test]
    #[ignore = "ses çıkarır"]
    fn canli_cumleler_sirayla_okunur() {
        let k = Konusmaci::yeni().unwrap();
        let bas = std::time::Instant::now();
        k.ekle("Merhaba.");
        k.ekle("Bu ikinci cümle, birincinin ardından gelir.");
        let mut ilk = None;
        while bas.elapsed().as_secs() < 15 {
            std::thread::sleep(std::time::Duration::from_millis(10));
            let s = ses::konus::soylenen(std::time::Duration::ZERO);
            if s.is_some() && ilk.is_none() {
                ilk = Some(bas.elapsed());
                println!("{} kulaklik {}", k.ad, s.as_ref().unwrap().kulaklik);
            }
            if ilk.is_some() && s.is_none() {
                break;
            }
        }
        println!("ilk {ilk:?} son {:?}", bas.elapsed());
        assert!((2..14).contains(&bas.elapsed().as_secs()));
        k.ekle("Bu uzun cümle yarıda kesilecek, sonuna kadar okunmamalı, çünkü araya girildi.");
        std::thread::sleep(std::time::Duration::from_millis(900));
        let t = std::time::Instant::now();
        k.sus();
        while k.konusuyor() {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        println!("susma {:?}", t.elapsed());
        assert!(t.elapsed().as_millis() < 200);
    }
}
