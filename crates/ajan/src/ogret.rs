//! "Göster, öğrensin": kullanici bir isi bir kez kendisi yapar, Ajan adimlari kaydeder ve sonra
//! adiyla cagrilinca tekrarlar.
//!
//! Kayit yalniz `basla` ile `bitir` arasinda surer, bellekte tutulur ve ancak ad verilince yazilir.
//! Parola ve belirsiz yazi hic saklanmaz (`kayit.rs`); oynatma yalniz motordan gecer (`oynat.rs`).
mod depo;
mod kasa;
mod kayit;
mod oynat;
pub(crate) mod parola;

#[cfg(all(windows, test))]
mod canli;
#[cfg(test)]
mod tests;

use depo::Is;
use guvenlik::fold;
use kayit::{Bitis, Cevre, Kayit};
use motor::Engine;
use ortak::{Desktop, Elements, Mode, StopToken};
use oynat::{Durak, Hal, Oynatici, Sureler};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;

pub type Bildir = Arc<dyn Fn(&str) + Send + Sync>;

enum Durum {
    Bos,
    Suruyor { dur: Arc<AtomicBool>, bitti: Arc<AtomicBool>, is: JoinHandle<Kayit> },
    /// Bitti, adi bekleniyor.
    Adsiz(Kayit),
}

/// Kullanicinin kendi yapacagi adimda duran oynatma.
#[derive(Clone)]
struct Yarim {
    is: Is,
    sira: usize,
    hal: Hal,
}

struct Ic {
    cevre: Cevre,
    yol: Option<PathBuf>,
    kasa: Arc<dyn kasa::ParolaKasasi>,
    sure: Sureler,
    durum: Mutex<Durum>,
    yarim: Mutex<Option<Yarim>>,
    oynuyor: AtomicBool,
}

#[derive(Clone)]
pub struct Ogret(Arc<Ic>);

fn kilit<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

struct Oynuyor<'a>(&'a AtomicBool);
impl Drop for Oynuyor<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

impl Ogret {
    /// `kisayol`: komut cubugunun ayarlardaki kisayolu; kayda girmez.
    pub fn yeni(elements: Arc<dyn Elements>, desktop: Arc<dyn Desktop>, kisayol: Option<String>) -> Self {
        let mut kisayollar: Vec<String> = vec!["ctrl+alt+space".into(), "ctrl+shift+space".into()];
        kisayollar.extend(kisayol);
        let cevre = Cevre { elements, desktop, sinif: Arc::new(giris::pencere_sinifi), kisayollar };
        let yol = crate::veri_klasoru_yolu().map(|d| d.join("Ajan").join("ogretilenler.json"));
        Self::kur(cevre, yol, Sureler::default())
    }

    /// Gercek masaustuyle.
    pub fn varsayilan(kisayol: Option<String>) -> Self {
        Self::yeni(Arc::new(ogeler::UiaElements::new()), Arc::new(ogeler::WinDesktop::new()), kisayol)
    }

    fn kur(cevre: Cevre, yol: Option<PathBuf>, sure: Sureler) -> Self {
        Self::kur_kasa(cevre, yol, Arc::new(kasa::WinKasa), sure)
    }

    fn kur_kasa(cevre: Cevre, yol: Option<PathBuf>, kasa: Arc<dyn kasa::ParolaKasasi>, sure: Sureler) -> Self {
        Ogret(Arc::new(Ic {
            cevre,
            yol,
            kasa,
            sure,
            durum: Mutex::new(Durum::Bos),
            yarim: Mutex::default(),
            oynuyor: AtomicBool::new(false),
        }))
    }

    fn yol(&self) -> Result<&PathBuf, String> {
        self.0.yol.as_ref().ok_or_else(|| "Veri klasörü bulunamadı.".into())
    }

    /// Kaydi baslatir. `bildir` yalniz kayit kendiliginden biterse (sure, adim siniri) cagrilir.
    pub fn basla(&self, bildir: Bildir) -> Result<String, String> {
        self.biteni_al();
        let mut d = kilit(&self.0.durum);
        // Kilit altinda bakilir: `surdur` once bayragi kaldirir, sonra bu kilidi alir.
        if self.0.oynuyor.load(Ordering::SeqCst) {
            return Err("Şu an öğretilmiş bir işi yapıyorum; bitince öğret.".into());
        }
        match &*d {
            Durum::Bos => {}
            Durum::Suruyor { .. } => return Err("Zaten izliyorum. Bitince: /ogret bitir <ad>".into()),
            Durum::Adsiz(_) => {
                return Err("Önceki kaydın adı bekleniyor: /ogret bitir <ad> ya da /ogret iptal".into());
            }
        }
        let (tx, rx) = std::sync::mpsc::sync_channel(4096);
        let kanca = giris::Kayitci::baslat(tx, kayit::EN_COK_SURE).map_err(|e| format!("Kayıt başlatılamadı: {}", oynat::hata_metni(&e)))?;
        let (dur, bitti) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
        let (dur2, bitti2, cevre) = (dur.clone(), bitti.clone(), self.0.cevre.clone());
        let is = std::thread::Builder::new()
            .name("ogret".into())
            .spawn(move || {
                let k = kayit::dongu(cevre, &rx, &kanca.durum(), &dur2, kayit::EN_COK_SURE);
                drop(kanca);
                bitti2.store(true, Ordering::SeqCst);
                match k.son {
                    Bitis::Kullanici => {}
                    Bitis::Sure => bildir("10 dakika doldu, izlemeyi bitirdim. Kaydetmek için: /ogret bitir <ad>"),
                    Bitis::Adim => bildir("Adım sınırına (200) gelindi, izlemeyi bitirdim. Kaydetmek için: /ogret bitir <ad>"),
                    Bitis::Kayip => bildir("Bazı hareketleri kaçırdım, bu kayıt kullanılamaz. Baştan göster: /ogret"),
                }
                k
            })
            .map_err(|e| format!("Kayıt başlatılamadı: {e}"))?;
        *d = Durum::Suruyor { dur, bitti, is };
        Ok("İzliyorum. İşi kendin yap; bitince “öğretme bitti, adı fatura” de ya da /ogret bitir <ad> yaz. \
            En çok 10 dakika ve 200 adım. Parolalar tuş kaydından alınmaz; ilk çalıştırmada Windows kimlik penceresinde sorulur."
            .into())
    }

    /// Kendiliginden biten kaydi yerlestirir: kullanilabilirse adi beklenir, degilse yenisine yer acar.
    fn biteni_al(&self) {
        let eski = {
            let mut d = kilit(&self.0.durum);
            if !matches!(&*d, Durum::Suruyor { bitti, .. } if bitti.load(Ordering::SeqCst)) {
                return;
            }
            std::mem::replace(&mut *d, Durum::Bos)
        };
        // Kilit altinda beklenmez: `bildir` bu nesneyi sorabilir.
        let Durum::Suruyor { is, .. } = eski else { return };
        let Ok(k) = is.join() else { return };
        if k.son != Bitis::Kayip && !k.adimlar.is_empty() {
            let mut d = kilit(&self.0.durum);
            // Beklerken baslatilan yeni kayit ezilmez.
            if matches!(*d, Durum::Bos) {
                *d = Durum::Adsiz(k);
            }
        }
    }

    /// Izleme simdi suruyor mu?
    pub fn aktif_mi(&self) -> bool {
        matches!(&*kilit(&self.0.durum), Durum::Suruyor { bitti, .. } if !bitti.load(Ordering::SeqCst))
    }

    /// Izlemeyi durdurur; kayit varsa verir.
    fn durdur(&self) -> Result<Option<Kayit>, String> {
        // Kilit altinda beklenmez: `bildir` bu nesneyi sorabilir.
        let eski = std::mem::replace(&mut *kilit(&self.0.durum), Durum::Bos);
        match eski {
            Durum::Bos => Ok(None),
            Durum::Adsiz(k) => Ok(Some(k)),
            Durum::Suruyor { dur, is, .. } => {
                dur.store(true, Ordering::SeqCst);
                is.join().map(Some).map_err(|_| "Kayıt sırasında bir hata oldu; işi baştan göster.".into())
            }
        }
    }

    /// Izlemeyi bitirir ve adla kaydeder; adimlarin ozetini doner. Ad yoksa ya da doluysa kayit
    /// bellekte bekler. Var olan isin yerine yalniz `degistir` koyar.
    pub fn bitir(&self, ad: Option<&str>) -> Result<String, String> {
        self.bitir_ve_yaz(ad, false)
    }

    /// `bitir` gibi; ayni adli isin yerine koyar.
    pub fn degistir(&self, ad: &str) -> Result<String, String> {
        self.bitir_ve_yaz(Some(ad), true)
    }

    fn bitir_ve_yaz(&self, ad: Option<&str>, degistir: bool) -> Result<String, String> {
        let Some(k) = self.durdur()? else {
            return Err("Süren bir öğretme yok. Başlamak için: /ogret".into());
        };
        if k.son == Bitis::Kayip {
            return Err("Bazı hareketleri kaçırdım, bu kayıt kullanılamaz. İşi baştan göster: /ogret".into());
        }
        if k.adimlar.is_empty() {
            return Err("Kaydedilecek bir hareket görmedim. Baştan göstermek için: /ogret".into());
        }
        let r = self.kaydet(ad, &k, degistir);
        if r.is_err() {
            let mut d = kilit(&self.0.durum);
            if matches!(*d, Durum::Bos) {
                *d = Durum::Adsiz(k);
            }
        }
        r
    }

    fn kaydet(&self, ad: Option<&str>, k: &Kayit, degistir: bool) -> Result<String, String> {
        let ad = depo::ad_denetle(ad.unwrap_or_default())?;
        let is = Is { ad: ad.clone(), pencereler: k.pencereler.clone(), adimlar: k.adimlar.clone() };
        let (eklendi, eski) = depo::kaydet_degistir(self.yol()?, &is, degistir)?;
        if !eklendi {
            return Err(format!(
                "“{ad}” adında bir iş zaten var; üzerine yazmadım. Başka bir ad ver ya da eskisinin yerine koy: /ogret degistir {ad}"
            ));
        }
        if let Some(eski) = eski {
            for k in eski.parola_kimlikleri() {
                let _ = self.0.kasa.sil(&k);
            }
        }
        let mut s = format!("“{ad}” öğrenildi ({} adım):\n{}", is.adimlar.len(), is.ozet());
        let parola_say = is.adimlar.iter().filter(|k| matches!(k.adim, depo::Adim::Parola { .. })).count();
        if parola_say > 0 {
            s.push_str(&format!("\n{parola_say} parola adımı ilk çalıştırmada Windows kimlik penceresiyle sorulup güvenli kasada saklanacak."));
        }
        let elle = is.adimlar.iter().filter(|k| matches!(k.adim, depo::Adim::Elle { .. })).count();
        if elle > 0 {
            s.push_str(&format!("\n{elle} adımda durup senin yapmanı isteyeceğim."));
        }
        if k.atlanan > 0 {
            s.push_str("\nBaşlat, görev çubuğu ve masaüstü hareketlerini almadım; gereken programı kendim açarım.");
        }
        s.push_str(&format!("\nYaptırmak için: “{ad} işini yap”"));
        Ok(s)
    }

    /// Suren ya da adi beklenen kaydi siler. `true`: silinecek bir sey vardi.
    pub fn iptal(&self) -> bool {
        !matches!(self.durdur(), Ok(None))
    }

    pub fn oynat(&self, engine: &Arc<Engine>, stop: &StopToken, ad: &str, durum: &dyn Fn(&str)) -> Result<String, String> {
        let is = depo::bul(self.yol()?, ad)?;
        self.surdur(engine, stop, Yarim { is, sira: 0, hal: Hal::default() }, durum)
    }

    /// Kullanicinin yapacagi adimda duran isi surdurur.
    pub fn devam(&self, engine: &Arc<Engine>, stop: &StopToken, durum: &dyn Fn(&str)) -> Result<String, String> {
        let y = kilit(&self.0.yarim).clone().ok_or("Yarım kalan bir iş yok.")?;
        self.surdur(engine, stop, y, durum)
    }

    fn surdur(&self, engine: &Arc<Engine>, stop: &StopToken, y: Yarim, durum: &dyn Fn(&str)) -> Result<String, String> {
        match engine.mode() {
            Mode::DryRun | Mode::Guide => {
                return Ok(format!("Bu kipte hiçbir şeye dokunmam. “{}” işinin planı:\n{}", y.is.ad, y.is.ozet()));
            }
            Mode::Background => return Err("Öğretilen işler fare ve klavye ister; sürüş kipine geç.".into()),
            Mode::Drive => {}
        }
        if self.0.oynuyor.swap(true, Ordering::SeqCst) {
            return Err("Zaten öğretilmiş bir işi yapıyorum.".into());
        }
        let _o = Oynuyor(&self.0.oynuyor);
        if self.aktif_mi() {
            return Err("Şu an seni izliyorum; önce öğretmeyi bitir.".into());
        }
        *kilit(&self.0.yarim) = None;
        let Yarim { is, sira, hal } = y;
        let c = &self.0.cevre;
        let mut o = Oynatici::yeni(engine, stop, &*c.elements, &*c.desktop, &*self.0.kasa, durum, self.0.sure, hal);
        let r = o.oynat(&is, sira);
        let hal = o.hal;
        let Err((i, d)) = r else { return Ok(format!("“{}” işi bitti ({} adım).", is.ad, is.adimlar.len())) };
        let no = i + 1;
        let anlat = is.adimlar.get(i).map(|k| is.anlat(k)).unwrap_or_default();
        let sakla = |sira| *kilit(&self.0.yarim) = Some(Yarim { is: is.clone(), sira, hal });
        match d {
            Durak::Elle(s) if no == is.adimlar.len() => Ok(format!("{no}. adımda durdum. {s}; iş onunla bitiyor.")),
            Durak::Elle(s) => {
                sakla(no);
                Ok(format!("{no}. adımda durdum. {s}, sonra “/ogret devam” yaz."))
            }
            Durak::Bekle(s) => {
                sakla(i);
                Err(format!("{no}. adımda durdum ({anlat}): {s}. Düzeltince “/ogret devam” yaz."))
            }
            Durak::Sor(s) => {
                sakla(i);
                Err(format!("{no}. adımda durdum ({anlat}): {s}"))
            }
            Durak::Kes(s) => Err(format!("{no}. adımda durdum ({anlat}): {s}. Sonraki adımlara geçmedim.")),
        }
    }

    pub fn adlar(&self) -> Vec<String> {
        self.yol().and_then(|y| depo::hepsi(y)).unwrap_or_default().into_iter().map(|i| i.ad).collect()
    }

    pub fn listele(&self) -> Result<String, String> {
        let v = depo::hepsi(self.yol()?)?;
        if v.is_empty() {
            return Ok("Henüz bir iş öğretmedin. Başlamak için: “sana bir iş öğreteceğim”".into());
        }
        let satir = |(i, x): (usize, &Is)| {
            let mut p: Vec<&str> = x.pencereler.iter().map(|p| p.program()).collect();
            p.dedup();
            format!("{}. {} ({} adım; {})", i + 1, x.ad, x.adimlar.len(), p.join(", "))
        };
        Ok(format!("Öğrettiğin işler:\n{}", v.iter().enumerate().map(satir).collect::<Vec<_>>().join("\n")))
    }

    pub fn sil(&self, ad: &str) -> Result<String, String> {
        let silinen = depo::sil(self.yol()?, ad)?;
        for k in silinen.parola_kimlikleri() {
            let _ = self.0.kasa.sil(&k);
        }
        let ad = silinen.ad;
        let mut y = kilit(&self.0.yarim);
        if y.as_ref().is_some_and(|y| depo::ayni_ad(&y.is.ad, &ad)) {
            *y = None;
        }
        Ok(format!("“{ad}” işini unuttum."))
    }

    /// `/ogret`ten sonraki metin. `yap` ve `devam` uzun surer: is parcaciginda cagrilmali.
    pub fn komut(
        &self,
        arg: &str,
        engine: &Arc<Engine>,
        stop: &StopToken,
        bildir: Bildir,
        durum: &dyn Fn(&str),
    ) -> Result<String, String> {
        let arg = arg.trim();
        let (ilk, kalan) = arg.split_once(char::is_whitespace).map_or((arg, ""), |(a, b)| (a, b.trim()));
        match fold(ilk).as_str() {
            "" | "basla" => self.basla(bildir),
            "bitir" | "bitti" => self.bitir((!kalan.is_empty()).then_some(kalan)),
            "degistir" if !kalan.is_empty() => self.degistir(kalan),
            "iptal" => Ok(if self.iptal() { "Kaydı sildim, hiçbir şey öğrenmedim." } else { "Süren bir öğretme yok." }.into()),
            "liste" | "listele" => self.listele(),
            "devam" => self.devam(engine, stop, durum),
            "sil" if !kalan.is_empty() => self.sil(kalan),
            "yap" if !kalan.is_empty() => self.oynat(engine, stop, kalan, durum),
            _ => Err("Kullanım: /ogret · /ogret bitir <ad> · /ogret degistir <ad> · /ogret iptal · /ogret liste · /ogret yap <ad> · /ogret devam · /ogret sil <ad>".into()),
        }
    }
}

/// Sozcukler: ozgun ve sade yazim; bastaki ve sondaki dolgu atilir.
fn sozcukler(metin: &str) -> Option<Vec<(&str, String)>> {
    let m = metin.trim();
    if m.starts_with('/') || m.contains('\n') || m.chars().count() > 160 {
        return None;
    }
    let mut v: Vec<(&str, String)> = m
        .split_whitespace()
        .map(|h| h.trim_matches(['.', ',', '!', '?', ';', ':', '"', '“', '”']))
        .filter(|h| !h.is_empty())
        .map(|h| (h, fold(h)))
        .collect();
    let dolgu = |s: &str| matches!(s, "ajan" | "hey" | "lutfen" | "hadi" | "haydi" | "simdi" | "tamam");
    while v.first().is_some_and(|s| dolgu(&s.1)) {
        v.remove(0);
    }
    while v.last().is_some_and(|s| dolgu(&s.1)) {
        v.pop();
    }
    Some(v)
}

/// Net Turkce cumleyi komuta cevirir; emin degilse None.
pub fn cumle(metin: &str) -> Option<String> {
    let v = sozcukler(metin)?;
    let s: Vec<&str> = v.iter().map(|x| x.1.as_str()).collect();
    // Soru yalniz listeyi sorar; "öğretme bitti mi?" komut degildir.
    if metin.contains('?') {
        return matches!(s[..], ["sana", "neler" | "ne", "ogrettim"]).then(|| "/ogret liste".into());
    }
    let ham = |a: usize, b: usize| v[a..b].iter().map(|x| x.0).collect::<Vec<_>>().join(" ");
    let sabit = match s.join(" ").as_str() {
        "sana bir is ogretecegim" | "sana is ogretecegim" | "sana yeni bir is ogretecegim" | "sana bir sey ogretecegim"
        | "sana bir is ogreteyim" | "sana bir sey ogreteyim" | "sana bir isi ogretecegim" | "beni izle ogren"
        | "beni izle ve ogren" | "beni izleyip ogren" | "beni izleyerek ogren" | "izle ogren" | "izle ve ogren"
        | "yaptiklarimi izle ve ogren" | "yaptigimi izle ve ogren" | "ogretmeye basliyorum" | "ogretmeyi baslat" => "/ogret",
        "ogretme bitti" | "ogretmeyi bitir" | "ogretmeyi bitirdim" | "ogretmem bitti" => "/ogret bitir",
        "ogretmeyi iptal et" | "ogretmekten vazgectim" | "ogretmeyi birak" => "/ogret iptal",
        "ogrettiklerimi goster" | "ogrettiklerimi listele" | "ogrettigim isleri goster" | "ogrettigim isleri listele"
        | "sana neler ogrettim" | "sana ne ogrettim" => "/ogret liste",
        "ogrettigim ise devam et" => "/ogret devam",
        _ => "",
    };
    if !sabit.is_empty() {
        return Some(sabit.into());
    }
    let n = s.len();
    let (a, b) = match s[..] {
        ["ogretme" | "ogretmem", "bitti", "adi", .., "olsun"] if n > 4 => (3, n - 1),
        ["ogretme" | "ogretmem", "bitti", "adi", ..] if n > 3 && s[n - 1] != "olsun" => (3, n),
        ["bunu", .., "adiyla" | "diye" | "ismiyle", "ogren"] if n > 3 => (1, n - 2),
        _ => return None,
    };
    let ad = depo::ad_denetle(&ham(a, b)).ok()?;
    // "adı ne olsun", "adını sen koy" gibi cumleler ad vermez.
    let bos = ["ne", "sen", "bilmiyorum", "yok", "henuz", "bu", "su"];
    (n <= 10 && !fold(&ad).split(' ').any(|k| bos.contains(&k))).then(|| format!("/ogret bitir {ad}"))
}

/// "fatura işini yap" yalniz ogretilmis bir ad icin (`adlar`: `Ogret::adlar`).
pub fn is_cumlesi(metin: &str, adlar: impl FnOnce() -> Vec<String>) -> Option<String> {
    let v = sozcukler(metin)?;
    let s: Vec<&str> = v.iter().map(|x| x.1.as_str()).collect();
    let bas = match s[..] {
        ["ogrettigim", ..] => 1,
        ["sana", "ogrettigim", ..] => 2,
        _ => 0,
    };
    let (komut, son) = match s[bas..] {
        [.., "isini", "yap" | "tekrarla" | "calistir" | "baslat" | "yapar", "misin"] if bas + 3 < s.len() => ("yap", 3),
        [.., "isini", "yap" | "tekrarla" | "calistir" | "baslat"] if bas + 2 < s.len() => ("yap", 2),
        [.., "isini", "unut" | "sil"] if bas > 0 && bas + 2 < s.len() => ("sil", 2),
        _ => return None,
    };
    if metin.contains('?') && s.last() != Some(&"misin") {
        return None;
    }
    let ad = s[bas..s.len() - son].join(" ");
    adlar().into_iter().find(|a| fold(a) == ad).map(|a| format!("/ogret {komut} {a}"))
}
