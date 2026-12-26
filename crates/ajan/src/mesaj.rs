//! Modelsiz mesaj ve yazi: "WhatsApp'ta Ahmet'e yarın geliyorum yaz", "Not Defteri'ne şunu yaz: ...".
//! Alici, arama sonucu ve sohbet basligiyla kesin dogrulanmadan hicbir sey yazilmaz. Her girdi
//! `Engine::act_with` ile gider: risk kapisi, onay ve iki Esc gecerlidir.
mod cumle;
pub mod emin;
#[cfg(test)]
mod tests;

pub use cumle::coz;

use guvenlik::fold;
use motor::{ActOptions, Cancel, Engine, Observation, ObserveOptions, StepStatus};
use ortak::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Hedef {
    /// Aranacak kisi ya da grup adi, eki atilmis.
    WhatsApp(String),
    Uygulama(&'static str),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Is {
    pub hedef: Hedef,
    pub metin: String,
    pub gonder: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Sonuc {
    Bitti(String),
    /// Hicbir sey yazilmadi; `adaylar` bos degilse kullanici birini secebilir.
    Sor { soru: String, adaylar: Vec<String> },
    /// Mesaj kutusuna dokunulmadi; is modele kalir. Metin, modele o ana dek yapilani anlatir.
    Modele(String),
    /// Kullanici araya girdi; `surdur` ayni asamadan devam edebilir.
    Kesildi(Asama, String),
    /// Yarida kalan metnin gidip gitmedigi ekrandan anlasilamadi: "evet" bastan yazip gonderir.
    Teyit(String),
    Durduruldu,
}

#[derive(Clone, Copy)]
pub struct Sureler {
    pub acilis: Duration,
    pub oge: Duration,
    /// Arama sonuclari bu kadar beklenip iki kez ayni gorulunce kesinlesir.
    pub durulma: Duration,
    pub yokla: Duration,
}
impl Default for Sureler {
    fn default() -> Self {
        let ms = Duration::from_millis;
        Sureler { acilis: ms(12_000), oge: ms(3_000), durulma: ms(600), yokla: ms(120) }
    }
}

/// Is hangi asamada kaldi?
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Asama {
    /// Mesaj kutusuna dokunulmadi.
    Once,
    /// Metnin tamami ya da bir kismi kutuda olabilir.
    Yazildi,
    /// Enter gitmis olabilir.
    Enter,
}

/// Karsilastirma icin ad: sade harfler, emoji yok.
fn sade_ad(s: &str) -> String {
    let t: String = fold(s).chars().filter(|c| c.is_ascii() || c.is_alphanumeric()).collect();
    t.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn sozcukler(s: &str) -> Vec<String> {
    fold(s).split(|c: char| !c.is_alphanumeric()).filter(|x| !x.is_empty()).map(str::to_string).collect()
}

/// Alici olarak kullanicinin kendi sohbeti ("kendime yaz").
const KENDIM: &str = "kendim";

/// "+90 551 111 22 33", "0551 111 22 33" -> ulke koduyla butun haneler. Numara olmayan ad None.
fn numara(s: &str) -> Option<String> {
    let r: String = s.chars().filter(char::is_ascii_digit).collect();
    let yalniz = s.chars().all(|c| c.is_ascii_digit() || c.is_whitespace() || "+()-\u{a0}\u{202a}\u{202c}\u{200e}".contains(c));
    (yalniz && (10..=15).contains(&r.len())).then(|| {
        let ham = r.strip_prefix("00").unwrap_or(&r);
        match ham.strip_prefix('0') {
            _ if s.trim_start_matches(|c: char| !c.is_ascii_digit() && c != '+').starts_with('+') => r.clone(),
            Some(k) if k.len() == 10 => format!("90{k}"),
            _ if ham.len() == 10 && r.len() == 10 => format!("90{ham}"),
            _ => ham.to_string(),
        }
    })
}

/// Listedeki ya da basliktaki ad aranan kisi mi? Kendi sohbetinin adi "(Siz)" ile biter.
fn eslesir(ad: &str, aranan: &str) -> bool {
    let kendi = ad.strip_suffix("(siz)").or_else(|| ad.strip_suffix("(you)")).map(str::trim_end);
    if aranan == KENDIM {
        return kendi.is_some();
    }
    match numara(aranan) {
        Some(n) => numara(kendi.unwrap_or(ad)).is_some_and(|x| x == n),
        None => ad == aranan,
    }
}

/// Uygulamayi one getirir; acik degilse acar. Yalniz bilinen uygulama adiyla cagrilir.
pub fn one_getir(e: &Engine, ad: &str, cancel: &Cancel) -> Result<()> {
    let exe = crate::pencere_duzen::exeler(ad);
    let acik = e.windows()?.into_iter().find(|w| exe.contains(&w.exe.as_str()));
    let a = match acik {
        Some(w) if w.foreground => return Ok(()),
        Some(w) => Action::FocusWindow { hwnd: w.hwnd },
        None => Action::OpenApp { name: ad.into() },
    };
    eyle(e, None, vec![a], cancel).map(drop)
}

/// `h` penceresine sirayla tus gonderir.
pub fn tusla(e: &Engine, h: isize, tuslar: impl Iterator<Item = String>, cancel: &Cancel) -> Result<()> {
    let o = e.observe(&ObserveOptions { image: false, window: Some(h), ..Default::default() })?;
    eyle(e, Some(o.id), tuslar.map(|combo| Action::Key { combo }).collect(), cancel).map(drop)
}

pub fn eyle(e: &Engine, id: Option<u64>, a: Vec<Action>, cancel: &Cancel) -> Result<Option<Observation>> {
    let r = e.act_with(id, a, &ActOptions { image: false, cancel: cancel.clone() });
    match r.steps.into_iter().find_map(|s| match s.status {
        StepStatus::Failed(x) => Some(x),
        StepStatus::Planned | StepStatus::Skipped => Some(Error::Unsupported("bu kipte yapılmadı".into())),
        StepStatus::Done => None,
    }) {
        Some(x) => Err(x),
        None => Ok(r.observation),
    }
}

/// `kalan`: kullanici araya girdigi icin yarida kalan isin asamasi; yeni iste `Asama::Once`.
pub fn yap(e: &Engine, stop: &StopToken, is: &Is, kalan: Asama, sure: Sureler, durum: &dyn Fn(&str)) -> Sonuc {
    let devir = stop.epoch();
    let son = iptalli(stop, |cancel| {
        let y = Yol { e, stop, cancel, devir, kalan, sure, durum, son: Default::default() };
        match &is.hedef {
            Hedef::WhatsApp(alici) => y.whatsapp(alici, &is.metin, is.gonder),
            Hedef::Uygulama(ad) => y.uygulama(ad, &is.metin, is.gonder),
        }
        .unwrap_or_else(|s| s)
    });
    match son {
        // Model "yazilmadi" sanip ikinci kez gondermesin; sorunun cevabi da isi bastan baslatir.
        Sonuc::Modele(_) | Sonuc::Sor { .. } if kalan != Asama::Once => Sonuc::Bitti(
            "Kaldığım yeri ekrandan doğrulayamadım; metin kutuda ya da gönderilmiş olabilir. İkinci kez yazmadım, sohbete bir bak.".into(),
        ),
        s => s,
    }
}

/// Kullanici dokunup elini cekince kalinan asamadan surer; kutudaki metin yeniden dogrulanir, ikinci kez gonderilmez.
pub fn surdurerek_yap(e: &Engine, stop: &StopToken, is: &Is, kalan: Asama, sure: Sureler, durum: &dyn Fn(&str)) -> Sonuc {
    let mut asama = kalan;
    crate::devam::surdurerek(stop, || {
        let r = yap(e, stop, is, asama, sure, durum);
        if let Sonuc::Kesildi(a, _) = &r {
            asama = *a;
        }
        let kesildi = matches!(r, Sonuc::Kesildi(..));
        (r, kesildi)
    })
}

/// `f`ye, gorev durdurulunca iptal olan bir belirtec verir.
pub fn iptalli<T>(stop: &StopToken, f: impl FnOnce(&Cancel) -> T) -> T {
    let cancel = Cancel::default();
    let bitti = AtomicBool::new(false);
    std::thread::scope(|s| {
        // Motor yalniz genel durdurmayi gorur; yeni istek bu isin belirtecini durdurur.
        s.spawn(|| {
            while !bitti.load(Ordering::SeqCst) {
                if stop.state() == GuardState::Stopped {
                    return cancel.cancel();
                }
                std::thread::sleep(Duration::from_millis(15));
            }
        });
        struct Bitir<'a>(&'a AtomicBool);
        impl Drop for Bitir<'_> {
            fn drop(&mut self) {
                self.0.store(true, Ordering::SeqCst);
            }
        }
        let _b = Bitir(&bitti);
        f(&cancel)
    })
}

struct Yol<'a> {
    e: &'a Engine,
    stop: &'a StopToken,
    cancel: &'a Cancel,
    devir: u64,
    kalan: Asama,
    sure: Sureler,
    durum: &'a dyn Fn(&str),
    /// Son adimin ardindan motorun verdigi, henuz bakilmamis ekran.
    son: std::cell::RefCell<Option<Observation>>,
}

type Adim<T> = std::result::Result<T, Sonuc>;

impl Yol<'_> {
    fn denetle(&self) -> Result<()> {
        self.stop.check()?;
        // Durum duzelse bile araya giren duraklatma isi bitirir.
        if self.stop.epoch() == self.devir { Ok(()) } else { Err(Error::Paused) }
    }

    fn hata(&self, x: Error, asama: Asama) -> Sonuc {
        if self.stop.state() == GuardState::Stopped || x == Error::Stopped {
            return Sonuc::Durduruldu;
        }
        let asama = asama.max(self.kalan);
        let kalan = match asama {
            Asama::Once => "Mesaj yazılmadı, hiçbir şey gönderilmedi.",
            Asama::Yazildi => "Metin kutuda kalmış olabilir; göndermedim.",
            Asama::Enter => "Mesajın gidip gitmediği belli değil.",
        };
        // Ret, dokunustan once gelir: is kendiliginden surup ayni onayi yeniden sormasin.
        if x != Error::Denied && (x == Error::Paused || self.stop.epoch() != self.devir) {
            return Sonuc::Kesildi(asama, kalan.into());
        }
        match (x, asama) {
            (Error::Denied, _) => Sonuc::Bitti(format!("Onay vermedin. {kalan}")),
            (Error::Blocked(s), _) => Sonuc::Bitti(format!("Güvenlik nedeniyle durdum: {s}. {kalan}")),
            (x, Asama::Once) => Sonuc::Modele(modele(&format!("bir adım yapılamadı ({x})"))),
            (_, Asama::Yazildi | Asama::Enter) => Sonuc::Bitti(format!("Bir adım yarıda kaldı. {kalan}")),
        }
    }

    fn bak(&self, h: isize) -> Result<Observation> {
        self.denetle()?;
        if let Some(o) = self.son.take().filter(|o| o.window.as_ref().is_some_and(|w| w.hwnd == h)) {
            return Ok(o);
        }
        self.e.observe(&ObserveOptions { image: false, window: Some(h), ..Default::default() })
    }

    fn yap(&self, o: &Observation, a: Action) -> Result<()> {
        self.denetle()?;
        self.son.take();
        let yeni = eyle(self.e, Some(o.id), vec![a], self.cancel)?;
        self.son.replace(yeni);
        Ok(())
    }

    /// `f` deger verene dek bakar; sure dolarsa None.
    fn bekle<T>(&self, h: isize, sure: Duration, mut f: impl FnMut(&Observation) -> Option<T>) -> Result<Option<(Observation, T)>> {
        let son = Instant::now() + sure;
        loop {
            let o = self.bak(h)?;
            if let Some(t) = f(&o) {
                return Ok(Some((o, t)));
            }
            if Instant::now() >= son {
                return Ok(None);
            }
            std::thread::sleep(self.sure.yokla);
        }
    }

    fn pencere(&self, ad: &'static str) -> Adim<WindowInfo> {
        (self.durum)(&format!("{ad} öne getiriliyor…"));
        let once = |x| self.hata(x, Asama::Once);
        self.denetle().and_then(|_| one_getir(self.e, ad, self.cancel)).map_err(once)?;
        let exe = crate::pencere_duzen::exeler(ad);
        let son = Instant::now() + self.sure.acilis;
        loop {
            self.denetle().map_err(once)?;
            if let Some(w) = self.e.windows().map_err(once)?.into_iter().find(|w| exe.contains(&w.exe.as_str())) {
                // Yeni acilan pencere kendiliginden one gelmeyebilir.
                if !w.foreground {
                    eyle(self.e, None, vec![Action::FocusWindow { hwnd: w.hwnd }], self.cancel).map_err(once)?;
                }
                return Ok(w);
            }
            if Instant::now() >= son {
                return Err(Sonuc::Modele(modele(&format!("{ad} penceresi açılmadı"))));
            }
            std::thread::sleep(self.sure.yokla);
        }
    }

    /// Kutuyu odaklar ve odakta oldugu bakisi verir.
    fn odakla(&self, h: isize, bul: impl Fn(&Observation) -> Option<Element>) -> Result<Option<(Observation, Element)>> {
        let Some((o, k)) = self.bekle(h, self.sure.oge, &bul)? else { return Ok(None) };
        if !k.focused {
            self.yap(&o, Action::ClickElement { no: k.no, button: Button::Left, count: 1 })?;
        }
        self.bekle(h, self.sure.oge, |o| bul(o).filter(|k| k.focused))
    }

    fn whatsapp(&self, alici: &str, metin: &str, gonder: bool) -> Adim<Sonuc> {
        let once = |x| self.hata(x, Asama::Once);
        let birak = |neden: &str| Err(Sonuc::Modele(modele(neden)));
        let h = self.pencere("WhatsApp")?.hwnd;
        let aranan = sade_ad(alici);
        // Arama kutusuna yazilan ve kullaniciya soylenen ad.
        let (arat, alici) = match aranan.as_str() {
            KENDIM => ("(Siz)", "kendin"),
            _ => (alici, alici),
        };
        let Some((ilk, _)) = self.bekle(h, self.sure.oge, |o| (!o.elements.is_empty()).then_some(())).map_err(once)? else {
            return birak("WhatsApp penceresinin öğeleri okunamadı");
        };
        // Kendi sohbeti ve numara tektir: dogru sohbet zaten aciksa aranmaz. Ayni adda iki kisi
        // olabilecegi icin adla istenen kisi her zaman aranir.
        if aranan == KENDIM || numara(&aranan).is_some() {
            let acik = arama_kutusu(&ilk)
                .filter(|a| mesaj_kutusu(&ilk, a.rect).is_some_and(|k| sohbet_onun_mu(&ilk, a.rect, &k, &aranan) == Some(true)));
            if let Some(a) = acik {
                return self.sohbete_yaz(h, a.rect, &aranan, alici, metin, gonder);
            }
        }
        (self.durum)(&format!("“{alici}” aranıyor…"));
        self.yap(&ilk, Action::Key { combo: "ctrl+f".into() }).map_err(once)?;
        let Some((o, arama)) = self.odakla(h, arama_kutusu).map_err(once)? else { return birak("arama kutusu bulunamadı") };
        let (mut o, mut arama) = (o, arama);
        if arama.value.as_deref().is_none_or(|v| !gorunen(v).trim().is_empty()) {
            self.yap(&o, Action::Key { combo: "ctrl+a".into() }).map_err(once)?;
            // Odak kaydiysa ad baska kutuya yazilmasin.
            match self.bekle(h, self.sure.oge, |o| arama_kutusu(o).filter(|k| k.focused)).map_err(once)? {
                Some(x) => (o, arama) = x,
                None => return birak("arama kutusu odakta kalmadı"),
            }
        }
        let onceki_adlar = sohbet_adlari(&o, arama.rect);
        self.yap(&o, Action::Type { text: arat.into() }).map_err(once)?;

        let yazilan = sade_ad(arat);
        let bas = Instant::now();
        let mut son_gorulen: Option<Vec<(i32, i32)>> = None;
        let bulunan = self
            .bekle(h, self.sure.oge, |o| {
                let kutu = arama_kutusu(o)?;
                let a = adaylar(o, kutu.rect, &aranan);
                let simdi: Vec<(i32, i32)> = a.iter().map(|e| e.rect.center()).collect();
                let aranmis = kutu.value.as_deref().is_none_or(|v| sade_ad(v) == yazilan);
                let ayni = son_gorulen.as_ref() == Some(&simdi);
                son_gorulen = Some(simdi);
                (aranmis && ayni && !a.is_empty() && bas.elapsed() >= self.sure.durulma).then_some((a, kutu.rect))
            })
            .map_err(once)?;
        let Some((o, (a, kutu))) = bulunan else {
            let o = self.bak(h).map_err(once)?;
            let mut yakin: Vec<String> = Vec::new();
            for ad in sohbet_adlari(&o, arama.rect).into_iter().chain(onceki_adlar) {
                let s = sade_ad(&ad);
                if yakin_mi(&aranan, &s) && !yakin.iter().any(|y| sade_ad(y) == s) {
                    yakin.push(ad);
                }
            }
            yakin.truncate(3);
            return match yakin.as_slice() {
                [] => birak(&format!("aramada adı tam olarak “{alici}” olan sohbet bulunamadı")),
                [bir] => Ok(Sonuc::Sor {
                    soru: format!("WhatsApp'ta “{alici}” adlı kişiyi bulamadım. “{bir}” mi demek istedin?"),
                    adaylar: yakin,
                }),
                cok => {
                    let adlar = cok.iter().map(|x| format!("“{x}”")).collect::<Vec<_>>().join(", ");
                    Ok(Sonuc::Sor { soru: format!("WhatsApp'ta “{alici}” adlı kişiyi bulamadım. Hangisi: {adlar}?"), adaylar: yakin })
                }
            };
        };
        let [satir] = a.as_slice() else {
            return Ok(Sonuc::Sor {
                soru: format!(
                    "Aramada “{alici}” adıyla {} sohbet var (kişi ya da grup). Yanlış kişiye gitmesin diye hiçbir şey yazmadım; hangisi?",
                    a.len()
                ),
                adaylar: vec![],
            });
        };
        // Satirda motorun "sec" eylemi sohbeti acmayabilir: gercek tik.
        let tik = match satir.role.as_str() {
            "row" | "cell" => {
                let (x, y) = satir.rect.center();
                Action::ClickPoint { x, y, button: Button::Left, count: 1 }
            }
            _ => Action::ClickElement { no: satir.no, button: Button::Left, count: 1 },
        };
        self.yap(&o, tik).map_err(once)?;

        let dogru = |o: &Observation| mesaj_kutusu(o, kutu).filter(|k| sohbet_onun_mu(o, kutu, k, &aranan) == Some(true));
        if self.bekle(h, self.sure.oge, &dogru).map_err(once)?.is_none() {
            let o = self.bak(h).map_err(once)?;
            let yanlis = mesaj_kutusu(&o, kutu).is_some_and(|k| sohbet_onun_mu(&o, kutu, &k, &aranan) == Some(false));
            if yanlis {
                return Ok(Sonuc::Bitti(format!("Açılan sohbet “{alici}” görünmüyor; hiçbir şey yazmadım. Sohbeti kendin açıp yeniden iste.")));
            }
            return birak(&format!("açılan sohbetin “{alici}” olduğu doğrulanamadı"));
        }
        self.sohbete_yaz(h, kutu, &aranan, alici, metin, gonder)
    }

    /// Acik sohbet her bakista yeniden dogrulanir; `kutu` arama kutusunun yeridir.
    fn sohbete_yaz(&self, h: isize, kutu: Rect, aranan: &str, alici: &str, metin: &str, gonder: bool) -> Adim<Sonuc> {
        let once = |x| self.hata(x, Asama::Once);
        let sonra = |x| self.hata(x, Asama::Yazildi);
        let birak = |neden: &str| Err(Sonuc::Modele(modele(neden)));
        let dogru = |o: &Observation| mesaj_kutusu(o, kutu).filter(|k| sohbet_onun_mu(o, kutu, k, aranan) == Some(true));
        let mut deneme = 0;
        loop {
            let Some((o, k)) = self.odakla(h, dogru).map_err(once)? else { return birak("mesaj kutusuna geçilemedi") };
            if self.kalan != Asama::Once {
                if let Some(s) = self.kaldigi_yerden(h, &o, &k, metin, &format!("“{alici}” sohbetin"), gonder, dogru, Some(kutu)) {
                    return s;
                }
            }
            match taslak(&k) {
                None => return birak("mesaj kutusunun boş olduğu doğrulanamadı"),
                Some(true) => {
                    return Ok(Sonuc::Bitti(format!(
                        "“{alici}” sohbetinde yarım kalmış bir mesaj var. Üstüne eklememek için yazmadım; onu gönder ya da sil, sonra yeniden iste."
                    )))
                }
                Some(false) => {}
            }
            (self.durum)(&format!("“{alici}” sohbetine yazılıyor…"));
            match self.yap(&o, Action::Type { text: metin.into() }) {
                Ok(()) => break,
                // Yeni acilan WhatsApp hala yukleniyordur; sohbet ve bos kutu bastan dogrulanir.
                Err(x) if yazmadan_kaldi(&x) => {
                    deneme += 1;
                    if deneme > 2 {
                        return Err(once(x));
                    }
                    std::thread::sleep(self.sure.durulma);
                }
                Err(x) => return Err(sonra(x)),
            }
        }
        if !gonder {
            return Ok(Sonuc::Bitti(format!("“{alici}” sohbetine yazdım, göndermedim.")));
        }
        self.gonder(h, metin, &format!("“{alici}” sohbetine"), dogru)
    }

    /// Yarida kalan metin: kutuda duran tamamlanip gonderilir, bos kutuya sorulmadan yeniden yazilmaz.
    /// None: kutudaki yazi bizim degil. `yer`: "“Ahmet” sohbetin"; `arama`: sohbet listesinin yeri.
    #[allow(clippy::too_many_arguments)]
    fn kaldigi_yerden(
        &self,
        h: isize,
        o: &Observation,
        k: &Element,
        metin: &str,
        yer: &str,
        gonder: bool,
        kutu: impl Fn(&Observation) -> Option<Element>,
        arama: Option<Rect>,
    ) -> Option<Adim<Sonuc>> {
        let sonra = |x| self.hata(x, Asama::Yazildi);
        if taslak(k) == Some(false) {
            return Some(Ok(match arama.is_some_and(|a| sohbette_var(o, a, k, metin)) {
                true => Sonuc::Bitti(format!("Mesaj {yer}de görünüyor; yeniden göndermedim.")),
                false => Sonuc::Teyit(format!("{yer}de yazı kutusu boş; metin gönderilmiş ya da silinmiş olabilir. Baştan yazayım mı?")),
            }));
        }
        k.value.as_ref()?;
        let Some(kutuda) = self.tam_deger(k) else {
            return Some(Ok(Sonuc::Bitti(format!("{yer}deki metnin tamamını okuyamadım, yarım kalmış olabilir; göndermedim. Bakıp Enter'a sen bas."))));
        };
        if !ayni_metin(&kutuda, metin) {
            // Zengin metin kutusu degerin sonuna satir sonu ekler.
            let kutuda = kutuda.trim_end_matches(['\r', '\n']);
            let kalan = metin.strip_prefix(kutuda).filter(|_| !kutuda.is_empty())?;
            let yaz = || {
                self.yap(o, Action::Key { combo: "ctrl+end".into() })?;
                match self.bekle(h, self.sure.oge, |o| kutu(o).filter(|k| k.focused))? {
                    Some((o, _)) => self.yap(&o, Action::Type { text: kalan.into() }),
                    None => Err(Error::NotFound("yazı kutusu".into())),
                }
            };
            if let Err(x) = yaz() {
                return Some(Err(sonra(x)));
            }
        }
        Some(match gonder {
            true => self.gonder(h, metin, &format!("{yer}e"), kutu),
            false => Ok(Sonuc::Bitti(format!("Metin {yer}de yazılı; göndermedim."))),
        })
    }

    /// Kutunun gorunen metni; listede kesilmisse tamami ayrica okunur. None: tamami okunamadi.
    fn tam_deger(&self, k: &Element) -> Option<String> {
        let v = k.value.as_deref()?;
        let v = if kesik_mi(v) { self.e.full_value(k.no)? } else { v.to_string() };
        Some(gorunen(&v))
    }

    /// Yeni iste metnin tamami bos kutuya yazilmistir: tam deger okunamiyorsa bas tarafi yeter.
    fn kutuda_mi(&self, k: &Element, metin: &str) -> bool {
        match self.tam_deger(k) {
            Some(v) => ayni_metin(&v, metin),
            None => self.kalan == Asama::Once && k.value.as_deref().is_some_and(|v| basi_ayni(v, metin)),
        }
    }

    /// Kutu hala dogru ve icinde yalniz bu metin varsa bir kez Enter'a basar.
    fn gonder(&self, h: isize, metin: &str, kime: &str, kutu: impl Fn(&Observation) -> Option<Element>) -> Adim<Sonuc> {
        let sonra = |x| self.hata(x, Asama::Yazildi);
        let hazir = self
            .bekle(h, self.sure.oge, |o| kutu(o).filter(|k| k.focused && self.kutuda_mi(k, metin)))
            .map_err(sonra)?;
        let Some((o, _)) = hazir else {
            return Ok(Sonuc::Bitti(format!("Metni {kime} yazdım ama kutudakini doğrulayamadım; göndermedim. Bakıp Enter'a sen bas.")));
        };
        if let Err(x) = self.yap(&o, Action::Key { combo: "enter".into() }) {
            // Bunlarda tus hic gitmemistir; gerisinde gitmis olabilir.
            return Err(match x {
                Error::Denied | Error::Stale(_) | Error::Blocked(_) | Error::NotFound(_) | Error::Unsupported(_) => {
                    self.hata(x, Asama::Yazildi)
                }
                Error::Stopped => Sonuc::Durduruldu,
                Error::Paused => self.hata(x, Asama::Enter),
                _ => Sonuc::Bitti("Gönderirken kesildi; mesajın gidip gitmediği belli değil. Yeniden göndermeden önce sohbete bak.".into()),
            });
        }
        // Enter gitti: bundan sonraki hicbir hata isi basa dondurmez.
        let bosaldi = self.bekle(h, self.sure.oge, |o| kutu(o).filter(|k| taslak(k) == Some(false)));
        Ok(Sonuc::Bitti(match bosaldi {
            Ok(Some(_)) => format!("Mesajı {kime} gönderdim."),
            _ => format!("Metni {kime} yazıp Enter'a bastım ama gittiğini göremedim. Yeniden göndermedim, sohbete bir bak."),
        }))
    }

    fn uygulama(&self, ad: &'static str, metin: &str, gonder: bool) -> Adim<Sonuc> {
        let once = |x| self.hata(x, Asama::Once);
        let sonra = |x| self.hata(x, Asama::Yazildi);
        let belge = ad == "Not Defteri";
        let h = self.pencere(ad)?.hwnd;
        let bul = |o: &Observation| if belge { belge_alani(o) } else { sohbet_kutusu(o) };
        let Some((mut o, k)) = self.odakla(h, bul).map_err(once)? else {
            return Err(Sonuc::Modele(modele(&format!("{ad} içinde yazılacak alan bulunamadı"))));
        };
        let mut metin = metin.to_string();
        if self.kalan != Asama::Once {
            if belge {
                // Belgede bizden once de yazi olabilir: yalniz sonunda metnin tamami duruyorsa kesindir.
                let var = self.tam_deger(&k).is_some_and(|v| v.trim_end().ends_with(metin.as_str()));
                return Ok(match var {
                    true => Sonuc::Bitti(format!("Metin {ad} içinde zaten yazılı.")),
                    false => Sonuc::Teyit(format!("Metnin bir kısmını {ad} içine yazmış olabilirim. Baştan yazayım mı?")),
                });
            }
            if let Some(s) = self.kaldigi_yerden(h, &o, &k, &metin, &format!("{ad} içerisin"), gonder, bul, None) {
                return s;
            }
        }
        if belge {
            // Var olan yazinin sonuna eklenir; secili metin silinmesin.
            self.yap(&o, Action::Key { combo: "ctrl+end".into() }).map_err(once)?;
            o = self.bak(h).map_err(once)?;
            if self.tam_deger(&k).or(k.value).is_some_and(|v| !v.trim().is_empty() && !v.ends_with('\n')) {
                metin.insert(0, '\n');
            }
        } else {
            match taslak(&k) {
                Some(true) => return Ok(Sonuc::Bitti(format!("{ad} kutusunda yarım kalmış bir yazı var; üstüne eklememek için yazmadım."))),
                None if gonder => return Err(Sonuc::Modele(modele(&format!("{ad} kutusunun boş olduğu doğrulanamadı")))),
                _ => {}
            }
        }
        (self.durum)(&format!("{ad} içine yazılıyor…"));
        self.yap(&o, Action::Type { text: metin.clone() }).map_err(sonra)?;
        if gonder {
            return self.gonder(h, &metin, &format!("{ad} kutusuna"), bul);
        }
        Ok(Sonuc::Bitti(format!("{ad} içine yazdım.")))
    }
}

/// Ekran onay sirasinda degisti: onay gecersiz sayildi, tek harf bile gonderilmedi.
fn yazmadan_kaldi(x: &Error) -> bool {
    matches!(x, Error::Stale(m) if m.starts_with("onay "))
}

fn modele(neden: &str) -> String {
    format!(
        "Ajan bu işi önce kendisi denedi, {neden}. Mesaj ya da metin YAZILMADI, GÖNDERİLMEDİ; arama kutusunda aranan ad kalmış olabilir. \
         Ekranın şimdiki halinden devam et."
    )
}

fn alan_mi(e: &Element) -> bool {
    matches!(e.role.as_str(), "field" | "document" | "combobox") && e.enabled && !e.password
}

fn mesaj_adi_mi(ad: &str) -> bool {
    let f = fold(ad);
    ["mesaj yaz", "mesaj gir", "mesajinizi", "type a message", "message to", "adli kisiye", "adli gruba"].iter().any(|k| f.contains(k))
}

/// Soldaki sohbet aramasi. Sohbetin icinde arama kutusu sagda acilir; o sayilmaz.
fn arama_kutusu(o: &Observation) -> Option<Element> {
    let p = o.window.as_ref()?.rect;
    let mut v: Vec<&Element> = o
        .elements
        .iter()
        .filter(|e| alan_mi(e) && e.role != "document" && !mesaj_adi_mi(&e.name) && e.rect.center().0 < p.x + p.w / 2)
        .filter(|e| sozcukler(&e.name).iter().any(|s| matches!(s.as_str(), "ara" | "arama" | "aratin" | "arayin" | "search")))
        .collect();
    if v.is_empty() {
        // WhatsApp, icine yazi girilince kutunun adini siler.
        v = o
            .elements
            .iter()
            .filter(|e| alan_mi(e) && e.role == "field" && e.focused && e.name.trim().is_empty())
            .filter(|e| e.rect.center().0 < p.x + p.w / 2 && e.rect.center().1 < p.y + p.h / 4)
            .collect();
    }
    if v.len() > 1 {
        v.retain(|e| e.focused);
    }
    match v[..] {
        [e] => Some(e.clone()),
        _ => None,
    }
}

fn mesaj_kutusu(o: &Observation, arama: Rect) -> Option<Element> {
    let v: Vec<&Element> =
        o.elements.iter().filter(|e| alan_mi(e) && mesaj_adi_mi(&e.name) && e.rect.center().0 >= arama.x + arama.w).collect();
    match v[..] {
        [e] => Some(e.clone()),
        _ => None,
    }
}

/// "Ahmet adlı kişiye mesaj yazın" -> "ahmet"
fn kutudaki_ad(kutu: &str) -> Option<String> {
    let s = sade_ad(kutu);
    let ad = [" adli ", " sohbetine "].iter().find_map(|k| s.split_once(k)).map(|(a, _)| a).or_else(|| s.strip_prefix("type a message to "))?;
    // "+44..." ve "(Siz)" adin parcasidir.
    let ad = ad.trim_matches(|c: char| " ,.:;\"'“”‘’".contains(c));
    (!ad.is_empty()).then(|| ad.to_string())
}

/// Acik sohbet aranan kisinin mi? None: anlasilamadi.
/// Baslik seridi arama kutusunun ustundeki bolgedir; mesaj balonlari oraya cikamaz.
fn sohbet_onun_mu(o: &Observation, arama: Rect, kutu: &Element, aranan: &str) -> Option<bool> {
    let serit = |e: &&Element| e.rect.x >= arama.x + arama.w && e.rect.center().1 < arama.y;
    if aranan == KENDIM {
        // "(Siz)" bir grubun adinda da gecebilir; bu alt yazi yalniz kisinin kendi sohbetindedir.
        let alt = |e: &Element| matches!(sade_ad(&e.name).as_str(), "kendinize mesaj gonderin" | "message yourself");
        return Some(o.elements.iter().filter(serit).any(|e| e.role == "text" && alt(e)));
    }
    if let Some(k) = kutudaki_ad(&kutu.name) {
        return Some(eslesir(&k, aranan));
    }
    let en_ust = o
        .elements
        .iter()
        .filter(serit)
        .filter(|e| e.role == "text" && !matches!(sade_ad(&e.name).as_str(), "" | "whatsapp"))
        .min_by_key(|e| (e.rect.center().1, e.rect.x));
    match en_ust {
        Some(e) if eslesir(&sade_ad(&e.name), aranan) => Some(true),
        Some(_) => None,
        None => o
            .elements
            .iter()
            .filter(serit)
            .any(|e| matches!(e.role.as_str(), "button" | "group" | "link") && eslesir(&sade_ad(&e.name), aranan))
            .then_some(true),
    }
}

/// Bos zengin metin kutulari gorunmez isaret tasir.
fn gorunen(s: &str) -> String {
    s.replace(['\u{feff}', '\u{200b}', '\u{200e}', '\u{200f}'], "")
}

/// Kutuda yazi var mi? None: okunamiyor.
fn taslak(k: &Element) -> Option<bool> {
    let v = gorunen(k.value.as_deref()?);
    let s = sade_ad(&v);
    // Bos kutu bazen ipucu metnini deger olarak verir.
    Some(!v.trim().is_empty() && s != sade_ad(&k.name) && !matches!(s.as_str(), "bir mesaj yazin" | "mesaj yazin" | "type a message"))
}

fn tek_bosluk(s: &str) -> String {
    gorunen(s).split_whitespace().collect::<Vec<_>>().join(" ")
}

fn ayni_metin(okunan: &str, yazilan: &str) -> bool {
    tek_bosluk(okunan) == tek_bosluk(yazilan)
}

/// Liste degeri 200 karakterde keser (`ogeler::secim::deger_kirp`).
fn kesik_mi(v: &str) -> bool {
    v.ends_with('…') && v.chars().count() > 200
}

fn basi_ayni(okunan: &str, yazilan: &str) -> bool {
    kesik_mi(okunan) && tek_bosluk(okunan).strip_suffix('…').is_some_and(|b| tek_bosluk(yazilan).starts_with(b.trim_end()))
}

/// Bizden giden son balon bu metin mi? Eski ya da karsi tarafin yazdigi ayni metin gonderildi demek degildir.
/// Giden balon saga yaslidir; yeri ya da metni kesin degilse false.
fn sohbette_var(o: &Observation, arama: Rect, kutu: &Element, metin: &str) -> bool {
    let k = kutu.rect;
    let giden = |e: &&Element| {
        let (x, y) = e.rect.center();
        let (sol, sag) = (e.rect.x - k.x, k.x + k.w - e.rect.x - e.rect.w);
        // Ustteki sohbet basligi kisi adidir.
        x > arama.x + arama.w && y > arama.y && y < k.y && e.no != kutu.no && sol - sag > k.w / 5
    };
    let son = o.elements.iter().filter(giden).filter(|e| !balon_eki(&e.name).is_empty()).max_by_key(|e| e.rect.y + e.rect.h);
    let m = sozcukler(metin);
    !m.is_empty() && son.is_some_and(|e| sozcukler(&e.name) == m || sozcukler(&balon_eki(&e.name)) == m)
}

/// Balon metninin sonundaki saat ve durum ("14:20 Okundu") atilmis hali; yalniz onlar varsa bos.
fn balon_eki(ad: &str) -> String {
    const DURUM: &[&str] = &["okundu", "iletildi", "gonderildi", "beklemede", "duzenlendi", "read", "delivered", "sent", "pending", "edited", "am", "pm"];
    let ad = gorunen(ad);
    let mut v: Vec<&str> = ad.split_whitespace().collect();
    while v.last().is_some_and(|w| {
        let f = fold(w);
        DURUM.contains(&f.trim_matches(|c: char| !c.is_alphanumeric())) || f.contains(':') && zaman_mi(&f)
    }) {
        v.pop();
    }
    v.join(" ")
}

/// Sohbet satirinin adi son mesajin onizlemesini de tasir: "Ahmet 14:20 selam" -> "Ahmet".
pub fn onizlemesiz(ad: &str) -> String {
    let v: Vec<&str> = ad.split_whitespace().collect();
    let n = zaman_yeri(&v.iter().map(|w| fold(w)).collect::<Vec<_>>()).unwrap_or(v.len());
    v[..n].join(" ")
}

/// Adi son mesajdan ayiran zamanin yeri. Ardindan saat gelen gun adi soyaddir: "Ali Cuma 14:20".
fn zaman_yeri<S: AsRef<str>>(v: &[S]) -> Option<usize> {
    let i = v.iter().position(|w| zaman_mi(w.as_ref())).filter(|i| *i > 0)?;
    let saat = |w: &str| w.contains(':') && zaman_mi(w);
    Some(if !saat(v[i].as_ref()) && v.get(i + 1).is_some_and(|w| saat(w.as_ref())) { i + 1 } else { i })
}

fn zaman_mi(s: &str) -> bool {
    const GUN: &[&str] = &["dun", "bugun", "yesterday", "today", "pazartesi", "sali", "carsamba", "persembe", "cuma", "cumartesi", "pazar"];
    let s = s.trim_matches(',');
    GUN.contains(&s) || s.contains([':', '.', '/']) && s.starts_with(|c: char| c.is_ascii_digit()) && s.ends_with(|c: char| c.is_ascii_digit())
}

/// Satirin tasidigi sohbet adi: ya butun ad ya da "Ahmet 14:20 selam" biciminin saatten oncesi.
fn satir_adi(ad: &str) -> String {
    let s = sade_ad(ad);
    let v: Vec<&str> = s.split(' ').collect();
    match zaman_yeri(&v) {
        Some(i) => v[..i].join(" ").trim_end_matches(',').to_string(),
        None => s,
    }
}

/// Arama kutusunun altindaki sohbet listesi ogeleri. Aramada "Mesajlar" basligindan sonrasi, bir sonraki
/// basliga dek, sohbetlerin icindeki iletilerdir.
fn liste<'o>(o: &'o Observation, arama: Rect) -> impl Iterator<Item = &'o Element> {
    let sol = move |e: &&Element| e.rect.center().1 > arama.y + arama.h && e.rect.center().0 < arama.x + arama.w + arama.h;
    let baslik = |adlar: &'static [&'static str]| {
        o.elements.iter().filter(sol).filter(move |e| e.role == "text" && adlar.contains(&sade_ad(&e.name).as_str())).map(|e| e.rect.y)
    };
    let mesajlar = baslik(&["mesajlar", "messages"]).max().unwrap_or(i32::MAX);
    let kisiler = baslik(&["kisiler", "contacts", "diger kisiler", "gruplar", "groups", "ortak gruplar"]).filter(|k| *k > mesajlar).min().unwrap_or(i32::MAX);
    o.elements
        .iter()
        .filter(sol)
        .filter(move |e| !(mesajlar..kisiler).contains(&e.rect.y) && e.enabled && matches!(e.role.as_str(), "row" | "cell" | "button" | "link" | "text" | "group"))
}

/// Adi aranan ile kesin ayni olan satirlar; bir satirin ic ice ogeleri tek sayilir.
fn adaylar(o: &Observation, arama: Rect, aranan: &str) -> Vec<Element> {
    let mut satirlar: Vec<Element> = Vec::new();
    for e in liste(o, arama).filter(|e| eslesir(&satir_adi(&e.name), aranan)) {
        let ic = |a: &Element, b: &Element| {
            let y = a.rect.center().1;
            y >= b.rect.y && y < b.rect.y + b.rect.h
        };
        match satirlar.iter_mut().find(|s| ic(s, e) || ic(e, s)) {
            Some(s) if s.role == "text" && e.role != "text" => *s = e.clone(),
            Some(_) => {}
            None => satirlar.push(e.clone()),
        }
    }
    satirlar
}

/// Kullaniciya sorulabilecek kisa adlar; mesaj parcalari elenir.
fn sohbet_adlari(o: &Observation, arama: Rect) -> Vec<String> {
    liste(o, arama)
        .filter_map(|e| {
            let ad = onizlemesiz(&e.name);
            (ad.split(' ').count() <= 4).then(|| ad.trim_end_matches(',').to_string())
        })
        .filter(|a| !a.is_empty())
        .collect()
}

/// Ses tanimanin bozdugu ya da eksik soylenen ad.
fn yakin_mi(aranan: &str, ad: &str) -> bool {
    let n = aranan.chars().count();
    if n < 3 || ad == aranan || ad.is_empty() {
        return false;
    }
    let bas = |uzun: &str, kisa: &str| uzun.strip_prefix(kisa).is_some_and(|k| k.starts_with(' '));
    bas(ad, aranan) || bas(aranan, ad) || uzaklik(aranan, ad) <= (n / 4).max(1)
}

fn uzaklik(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut d: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.chars().enumerate() {
        let mut capraz = std::mem::replace(&mut d[0], i + 1);
        for (j, y) in b.iter().enumerate() {
            let yeni = (capraz + (x != *y) as usize).min(d[j] + 1).min(d[j + 1] + 1);
            capraz = std::mem::replace(&mut d[j + 1], yeni);
        }
    }
    d[b.len()]
}

fn belge_alani(o: &Observation) -> Option<Element> {
    let v: Vec<&Element> = o.elements.iter().filter(|e| alan_mi(e) && e.role != "combobox").collect();
    v.iter().find(|e| e.focused).or(if let [e] = &v[..] { Some(e) } else { None }).map(|e| (*e).clone())
}

/// Sohbet programinin yazma kutusu; kod duzenleyicisi ya da arama kutusu sayilmaz.
fn sohbet_kutusu(o: &Observation) -> Option<Element> {
    let uygun = |e: &&Element| {
        let s = sozcukler(&e.name);
        alan_mi(e)
            && s.iter().any(|x| matches!(x.as_str(), "message" | "mesaj" | "mesaji" | "prompt" | "istem" | "ask" | "sor" | "reply" | "yanitla" | "chat" | "sohbet"))
            && !s.iter().any(|x| matches!(x.as_str(), "search" | "ara" | "arama" | "terminal"))
    };
    let mut v: Vec<&Element> = o.elements.iter().filter(uygun).collect();
    if v.len() > 1 {
        v.retain(|e| e.focused);
    }
    match v[..] {
        [e] => Some(e.clone()),
        _ => None,
    }
}
