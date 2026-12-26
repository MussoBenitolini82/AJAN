//! Tekrar freni: modelin ayni ekranda ise yaramayan adimi durmadan yinelemesini ve gonderilmis bir seyi
//! ikinci kez gondermesini keser; ayrica son adimin sonucunun gorulup gorulmedigini tutar.
//! Yalniz modelin araclari (`mcp`) bu yoldan gecer; modelsiz isler kendi denetimini yapar.
//! Durum bellekte kalir. Gunluge yalniz sabit kod yazilir.
use crate::gunluk::{reason, Reason};
use crate::metin::escape;
use crate::*;
use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

/// Ayni adim ayni ekranda bu kadar kez ise yaramadiysa bir daha gonderilmez.
const AYNI: u32 = 2;
/// Hareketli sayfada yalniz oge listesine bakilir; kanit zayif oldugundan sinir daha yuksek.
const ZAYIF: u32 = 4;
/// Art arda ilerlemesiz adim.
const BOS: u32 = 6;
/// Devralan model baska yol deneyebilsin diye kalan pay.
const DEVIR_PAYI: u32 = 3;
/// Kullanici acikca "bes kez bas" dediyse.
const ISTENEN_TEKRAR: u32 = 20;
const HATIRLA: usize = 64;
const EN_COK_KAYIT: usize = 32;
/// Gorev siniri bilinmeyen dis istemcide sayaclar bu kadar aradan sonra sifirlanir.
const ARA: Duration = Duration::from_secs(120);
/// Gonderim yolu: Enter ile dugme ayri sayilir.
const ENTER: u64 = 1;

const UYARI: &str = "UYARI: bu adım aynı ekranda işe yaramadı; yineleme, başka yol dene";
const UYARI_DONGU: &str = "UYARI: aynı iki ekran arasında gidip geliyorsun; başka yol dene";
const UYARI_HATA: &str = "UYARI: aynı adım aynı hatayı verdi; yineleme, başka yol dene";
const UYARI_BOS: &str = "UYARI: art arda adımlar ilerleme sağlamadı; dur ve ne olduğunu kullanıcıya söyle";
const GONDERILMIS: &str = "bu gönderim zaten bir kez yapıldı, sonucu görünmüyor olabilir; yineleme, kullanıcıya söyle";
/// Istek yanlis duyulmus olabilir: gonderim otomatik izinle gecmez.
const EMIN_DEGIL: &str = "İstek sesle geldi ve doğru duyulduğu kesin değil; göndermeden önce metne ve kime gittiğine bak";
const YINE_GONDER: &str = "Aynı içerik bu işte zaten bir kez gönderildi; ikinci kez gönderilecek";

/// Kullanici isteginde ayni seyin birden cok yapilmasi isteniyor mu?
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tekrar {
    #[default]
    Hayir,
    /// Sayi geciyor ama neyin yinelenecegi acik degil: ikinci gonderim sorulur.
    Belki,
    Evet,
}

/// Ekrana dokunan son adimdan geriye kalan kanit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SonAdim {
    #[default]
    Yok,
    /// Sonraki ekran (ya da aracin ciktisi) goruldu.
    Goruldu,
    /// Girdi gitti, ekran alinamadi.
    Gorulmedi,
    /// Ekran hic degismedi.
    Etkisiz,
    /// Hata, ret ya da engel.
    Hata,
    /// Basilmis olabilir; ekrana bakinca aciklanir.
    Belirsiz,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Kanit {
    /// Bu gorevde calisan arac sayisi.
    pub arac: u32,
    pub son: SonAdim,
}

pub(crate) type Kod = &'static str;

fn ozet(x: impl Hash) -> u64 {
    let mut h = DefaultHasher::new();
    x.hash(&mut h);
    h.finish()
}

/// Bir bakisin iki ozeti: `tam` pikselleri de icerir, `liste` hareketli sayfada da sabit kalir.
#[derive(Clone, Copy)]
struct Durum {
    tam: Option<u64>,
    liste: u64,
    dolu: bool,
}
impl Durum {
    fn new(s: &Snapshot) -> Self {
        let mut h = DefaultHasher::new();
        s.window.as_ref().map(|w| (w.hwnd, &w.title)).hash(&mut h);
        for e in &s.elements {
            (&e.role, &e.name, &e.value, e.enabled, e.focused).hash(&mut h);
            (e.rect.x, e.rect.y, e.rect.w, e.rect.h).hash(&mut h);
        }
        let liste = h.finish();
        Durum { tam: s.hash.map(|p| ozet((liste, p))), liste, dolu: !s.elements.is_empty() }
    }
}

fn oge<'a>(s: Option<&'a Snapshot>, no: u32) -> Option<&'a Element> {
    s?.elements.iter().find(|e| e.no == no)
}

/// Numaralar her bakista degisir: hedef adiyla ve yeriyle taninir.
fn anahtar(a: &Action, s: Option<&Snapshot>) -> Option<u64> {
    let hedef = |no: u32| oge(s, no).map(|e| (e.hwnd, &e.role, &e.name, (e.rect.x, e.rect.y, e.rect.w, e.rect.h))).ok_or(no);
    Some(match a {
        Action::ClickElement { no, button, count } => ozet((1, hedef(*no), format!("{button:?}"), count)),
        // Model ayni yeri birkac piksel oynatarak dener.
        Action::ClickPoint { x, y, button, count } => ozet((2, x >> 3, y >> 3, format!("{button:?}"), count)),
        Action::SetText { no, text } => ozet((3, hedef(*no), text)),
        Action::Type { text } => ozet((4, text)),
        Action::Key { combo } => ozet((5, tus_adi(combo))),
        Action::Scroll { dx, dy, at } => ozet((6, dx, dy, at)),
        Action::Drag { from, to } => ozet((7, from, to)),
        Action::OpenApp { name } => ozet((8, sade(name))),
        Action::OpenUrl { url } => ozet((9, url)),
        Action::FocusWindow { hwnd } => ozet((10, hwnd)),
        Action::Wait { .. } => return None,
    })
}

/// Partinin her adima kadarki ozeti; beklemeler sayilmaz. Tek adimli parti tek aracla aynidir.
fn onekler(actions: &[Action], s: Option<&Snapshot>) -> Vec<Option<u64>> {
    let mut son = None;
    actions
        .iter()
        .map(|a| {
            let k = anahtar(a, s)?;
            son = Some(son.map_or(k, |o: u64| ozet((o, k))));
            son
        })
        .collect()
}

fn sade(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).flat_map(char::to_lowercase).collect()
}

/// Ayni tusun obur adlari (`giris::tus`) tek ada iner: "Boşluk", "RETURN", "shift + control + S" -> "space", "enter", "ctrl+shift+s".
pub(crate) fn tus_adi(combo: &str) -> String {
    let mut degistirici = [("win", false), ("ctrl", false), ("alt", false), ("shift", false)];
    let mut tus = String::new();
    for p in combo.split('+') {
        let mut p: String = p
            .chars()
            .flat_map(char::to_lowercase)
            .filter_map(|c| match c {
                ' ' | '_' | '\u{307}' => None,
                'ı' => Some('i'),
                'ş' => Some('s'),
                'ğ' => Some('g'),
                'ü' => Some('u'),
                'ö' => Some('o'),
                'ç' => Some('c'),
                c => Some(c),
            })
            .collect();
        if p.len() > 1 {
            p.retain(|c| c != '-');
        }
        let ad = match p.as_str() {
            "control" | "kontrol" | "denetim" | "strg" => "ctrl",
            "ustkrkt" | "ustkarakter" => "shift",
            "option" => "alt",
            "windows" | "super" | "meta" | "cmd" => "win",
            "return" | "gir" | "giris" => "enter",
            "bosluk" => "space",
            "sekme" => "tab",
            "escape" | "kacis" => "esc",
            "geri" | "gerisil" => "backspace",
            "del" | "sil" => "delete",
            "ins" | "ekle" => "insert",
            "bas" => "home",
            "son" => "end",
            "" => "+",
            p => p,
        };
        match degistirici.iter_mut().find(|d| d.0 == ad) {
            Some(d) => d.1 = true,
            None => tus = ad.into(),
        }
    }
    let mut v: Vec<&str> = degistirici.iter().filter(|d| d.1).map(|d| d.0).collect();
    v.push(&tus);
    v.join("+")
}

/// Etkisi pencerede hic gorunmeyen tuslar serbestce yinelenir.
fn ses_tusu(a: &Action) -> bool {
    let Action::Key { combo } = a else { return false };
    matches!(
        tus_adi(combo).as_str(),
        "volumeup" | "sesac" | "volumedown" | "seskis" | "mute" | "volumemute" | "sessiz" | "playpause" | "oynat"
            | "medianext" | "mediaprev" | "nexttrack" | "prevtrack" | "sonraki" | "onceki"
    )
}

/// Ekran ayni kalsa da is yapilmistir: kopyalama, kaydetme, zaten one gelmis pencere, zaten yazili metin.
fn belli(a: &Action, s: &Snapshot) -> bool {
    match a {
        Action::Key { combo } => matches!(tus_adi(combo).as_str(), "ctrl+c" | "ctrl+s" | "ctrl+insert") || ses_tusu(a),
        Action::FocusWindow { hwnd } => s.window.as_ref().is_some_and(|w| w.hwnd == *hwnd),
        Action::OpenApp { name } => s.window.as_ref().is_some_and(|w| {
            let ad = sade(name);
            !ad.is_empty() && (sade(&w.exe).contains(&ad) || sade(&w.title).contains(&ad))
        }),
        Action::SetText { text, .. } => s.elements.iter().any(|e| e.value.as_deref() == Some(text.as_str())),
        _ => false,
    }
}

/// Reddedilirken modele soylenen ad; yazilan metin tekrarlanmaz.
fn ne(actions: &[Action], s: Option<&Snapshot>) -> String {
    let ad = |a: &Action| match a {
        Action::ClickElement { no, .. } => {
            format!("tikla \"{}\"", oge(s, *no).map_or(String::new(), |e| escape(&e.name, 60)))
        }
        Action::ClickPoint { .. } => "tikla (nokta)".into(),
        Action::Key { combo } => format!("tus {}", escape(combo, 40)),
        a => kind(a).into(),
    };
    let v: Vec<String> = actions.iter().filter(|a| !matches!(a, Action::Wait { .. })).take(6).map(ad).collect();
    v.join(" → ")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tur {
    /// Icerigi olan ve disari giden: mesaj, form, odeme, paylasim.
    Gonderme,
    Silme,
}

/// Onay nedenine gore geri alinamaz adim. Terminal, taninmayan oge ve pencere kapatma burada degildir.
fn geri_alinmaz(a: &Action, neden: &str, adli_odak: bool) -> Option<Tur> {
    let var = |l: &[&str]| l.iter().any(|x| neden.contains(x));
    if var(&["(silme", "(kaldırma", "silme kısayolu", "silme tuşu"]) {
        return Some(Tur::Silme);
    }
    let banka = var(&["Bankacılık veya ödeme"]);
    let gonderir = match a {
        Action::ClickElement { .. } | Action::ClickPoint { .. } => banka || var(&["Riskli öğeye tıklama"]),
        Action::Key { combo } if tus_adi(combo).ends_with("space") => banka || adli_odak && var(&["öğede boşluk tuşu"]),
        Action::Key { .. } => banka || var(&["Sohbet", "Riskli öğe odak", "formu gönderir"]),
        Action::Type { text } | Action::SetText { text, .. } => {
            text.contains(['\n', '\r']) && (banka || var(&["Sohbet", "Riskli öğe odak"]))
        }
        _ => false,
    };
    gonderir.then_some(Tur::Gonderme)
}

/// Yapilmak uzere olan geri alinamaz adim.
pub(crate) struct Gonderim {
    tur: Tur,
    yol: u64,
    hwnd: isize,
    exe: String,
    /// "(3) WhatsApp" ile "WhatsApp" ayni sohbettir.
    baslik: String,
    icerik: Option<String>,
    eylem: Option<u64>,
    ekran: Option<u64>,
}

struct Kayit {
    g: Gonderim,
    /// O gonderimden once ayni iste yazilmis arama/alici metinleri.
    gezinti: Vec<String>,
    /// Sonrasinda baska bir yere gidilmis olabilir.
    ara: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Gecit {
    Serbest,
    Sor(&'static str),
    Dur(&'static str),
}

#[derive(Default)]
pub(crate) struct Fren {
    gorev: u64,
    /// Gorev sinirini program bildirdi; dis MCP istemcisinde bilinmez.
    gorevli: bool,
    tekrar: Tekrar,
    emin_degil: bool,
    epoch: u64,
    son_an: Option<Instant>,
    ekranlar: VecDeque<u64>,
    listeler: VecDeque<u64>,
    /// (ekran, adim) -> (sayi, baska bir eski ekrana mi dondu)
    guclu: HashMap<(u64, u64), (u32, bool)>,
    zayif: HashMap<(u64, u64), u32>,
    /// adim+hata -> (liste, sayi)
    hatalar: HashMap<u64, (u64, Vec<(u64, u32)>)>,
    bos: u32,
    bekleyen: Option<String>,
    /// Bu iste dosya ya da komut ciktisi modele gitti.
    okudu: bool,
    gezinti: Vec<String>,
    gonderilen: VecDeque<Kayit>,
    arac: u32,
    son: SonAdim,
    biten: u64,
    /// Son cagri hatasizdi ve ekrani bekledigi gibi yeni bir hale getirdi.
    kesin: bool,
    /// Bu gorevde geri alinamaz bir adim (mesaj, odeme, silme) yapildi.
    gonderdi: bool,
    /// Gorevin ekrani ilerleten adimlari; `None` olunca is yeniden yapilabilir sayilmaz.
    iz: Vec<IzParti>,
    iz_yok: bool,
}

/// Bir cagrida yapilan adimlar ve modelin o an gordugu ekran.
#[derive(Debug, Clone)]
pub struct IzParti {
    pub window: Option<WindowInfo>,
    pub elements: Vec<Element>,
    pub actions: Vec<Action>,
}

/// Biten isin kaydi. `sonra`: son bakis.
#[derive(Debug, Clone)]
pub struct GorevIzi {
    pub partiler: Vec<IzParti>,
    pub bitince: String,
    pub window: Option<WindowInfo>,
    pub elements: Vec<Element>,
}
const IZ_SINIRI: usize = 6;

/// Biten bir cagrinin gorunen sonucu.
pub(crate) struct Biten<'a> {
    pub gorev: u64,
    pub actions: &'a [Action],
    pub once: Option<&'a Snapshot>,
    pub sonra: Option<&'a Snapshot>,
    pub hata: Option<(usize, &'a Error)>,
    /// Hatayi fren kendisi verdi.
    pub fren: bool,
    /// Ekran sure dolana dek durulmadi.
    pub hareketli: bool,
}

/// Turkce buyuk harfler de tutsun: "BULUNAMADI" ile "bulunamadı" ayni olur.
fn yalin(s: &str) -> String {
    s.to_lowercase().replace('\u{307}', "").replace('ı', "i")
}

/// Adimdan sonra beliren hata, soru ya da yukleme yazisi: isin bittigini program soyleyemez.
pub fn sorun_belirdi(once: &[Element], once_baslik: Option<&WindowInfo>, sonra: &[Element], baslik: Option<&WindowInfo>) -> bool {
    const SOZ: &[&str] = &[
        "hata", "başarısız", "bulunamadı", "açılamadı", "yapılamadı", "kaydedilemedi", "gönderilemedi", "emin misiniz", "istiyor musunuz", "ister misiniz",
        "onaylıyor musunuz", "zaten var", "zaten mevcut", "kaydedilsin", "kaydetmek ist", "değiştirilsin", "geçersiz", "engellendi", "reddedildi", "izniniz yok", "kullanılamıyor", "kullanılamaz", "erişilemiyor", "ulaşılamıyor", "oynatılamıyor", "açılamıyor", "kaldırıldı",
        "uyarı", "yanıt vermiyor", "tekrar dene", "yeniden dene", "izin ver", "oturum aç", "giriş yap", "yükleniyor", "yüklenmesini durdur", "lütfen bekle",
        "error", "failed", "not found", "are you sure", "do you want", "would you like", "already exists", "invalid", "denied", "blocked", "warning", "try again",
        "unavailable", "not available", "can't be reached", "sign in", "log in", "loading", "please wait",
    ];
    let soz: Vec<String> = SOZ.iter().map(|x| yalin(x)).collect();
    // Yeni one gelen pencerede soru varsa cevap bekliyordur.
    let kutu = baslik.zip(once_baslik).is_some_and(|(b, o)| b.hwnd != o.hwnd);
    let vardi = |ad: &str| once.iter().any(|e| e.name == ad) || once_baslik.is_some_and(|w| w.title == ad);
    sonra.iter().map(|e| e.name.as_str()).chain(baslik.map(|w| w.title.as_str())).any(|ad| {
        let k = yalin(ad);
        (kutu && k.trim_end().ends_with('?') || soz.iter().any(|x| k.contains(x.as_str()))) && !vardi(ad)
    })
}

/// Cok adimli partide degisen ekran son adimi kanitlamaz; yazilan ya da tiklanan ad yeni baslikta gorunmelidir.
fn son_adim_baslikta(actions: &[Action], once: Option<&Snapshot>, sonra: &Snapshot) -> bool {
    let mut l = actions.iter().filter(|a| !matches!(a, Action::Wait { .. })).rev();
    let aranan = match l.next() {
        Some(Action::ClickElement { no, .. }) => once.and_then(|o| o.elements.iter().find(|e| e.no == *no)).map(|e| e.name.as_str()),
        Some(Action::Key { combo }) if combo.eq_ignore_ascii_case("enter") => match l.next() {
            Some(Action::Type { text, .. }) => Some(text.as_str()),
            _ => None,
        },
        _ => None,
    };
    let Some(k) = aranan.map(|a| yalin(a.trim())).filter(|k| k.chars().count() >= 3) else { return false };
    let var = |s: &Snapshot| s.window.as_ref().is_some_and(|w| yalin(&w.title).contains(&k));
    var(sonra) && !once.is_some_and(var)
}

fn ekle(v: &mut VecDeque<u64>, x: u64) {
    if !v.contains(&x) {
        if v.len() == HATIRLA {
            v.pop_front();
        }
        v.push_back(x);
    }
}

fn akraba(a: &str, b: &str) -> bool {
    a.contains(b) || b.contains(a)
}

impl Fren {
    fn yeni_gorev(&mut self, tekrar: Tekrar) {
        *self = Fren { gorev: self.gorev + 1, gorevli: true, tekrar, epoch: self.epoch, ..Default::default() };
    }

    fn sayaclari_sil(&mut self) {
        self.guclu.clear();
        self.zayif.clear();
        self.hatalar.clear();
        self.bos = 0;
    }

    fn gorundu(&mut self, d: Durum) {
        d.tam.into_iter().for_each(|t| ekle(&mut self.ekranlar, t));
        ekle(&mut self.listeler, d.liste);
    }

    fn sinir(&self, n: u32) -> u32 {
        if self.tekrar == Tekrar::Evet { ISTENEN_TEKRAR } else { n }
    }

    pub fn gorev(&self) -> u64 {
        self.gorev
    }

    /// Girdi gonderilmeden once. Err: hicbir adim yapilmasin.
    pub fn basla(&mut self, epoch: u64, s: Option<&Snapshot>, actions: &[Action]) -> std::result::Result<(), (Kod, String)> {
        let ara = !self.gorevli && self.son_an.is_some_and(|t| t.elapsed() > ARA);
        self.son_an = Some(Instant::now());
        // Kullanici araya girdiyse ekran da onun; gonderilmis olan yine gonderilmistir.
        if self.epoch != epoch || ara {
            self.epoch = epoch;
            self.sayaclari_sil();
            self.ekranlar.clear();
            self.listeler.clear();
        }
        let d = s.map(Durum::new);
        d.into_iter().for_each(|d| self.gorundu(d));
        let onek = onekler(actions, s);
        let Some(son) = onek.iter().flatten().last().copied() else { return Ok(()) };
        if self.zaten_gonderildi(s, actions) {
            return Err(("gonderilmis", format!("{GONDERILMIS}. Hiçbir adım yapılmadı")));
        }
        if self.bos >= self.sinir(BOS) {
            return Err((
                "ilerlemesiz",
                format!("art arda {} adım ilerleme sağlamadı, yeni adım gönderilmedi; dur ve ne olduğunu kullanıcıya söyle", self.bos),
            ));
        }
        let Some(d) = d else { return Ok(()) };
        let ret = |kod, n: u32, neden: &str| {
            let ne = ne(actions, s);
            Err((kod, format!("{ne}: {n} kez denendi, {neden}; bu kez gönderilmedi. Başka yol dene ya da kullanıcıya söyle")))
        };
        if let Some((n, dongu)) = d.tam.and_then(|t| self.guclu.get(&(t, son))).copied().filter(|x| x.0 >= self.sinir(AYNI)) {
            return match dongu {
                true => ret("dongu", n, "aynı iki ekran arasında gidip geliyor"),
                false => ret("tekrar", n, "ekran hiç değişmedi"),
            };
        }
        if self.zayif.get(&(d.liste, son)).is_some_and(|n| *n >= self.sinir(ZAYIF)) {
            return ret("tekrar", 3, "ekrandaki öğeler hiç değişmedi");
        }
        for k in onek.iter().flatten() {
            if let Some((l, v)) = self.hatalar.get(k) {
                if let Some((_, n)) = v.iter().find(|x| *l == d.liste && x.1 >= self.sinir(AYNI)) {
                    return ret("ayni_hata", *n, "hep aynı hatayı verdi");
                }
            }
        }
        Ok(())
    }

    /// Cagri bitti. Modele eklenecek uyariyi ve gunluk kodunu dondurur.
    pub fn bitti(&mut self, b: Biten) -> Option<(Kod, &'static str)> {
        // Kesilen eski gorevin son adimi yenisinin sayacina yazilmasin.
        if b.gorev != self.gorev {
            return None;
        }
        self.biten += 1;
        self.kesin = false;
        let (once, sonra) = (b.once.map(Durum::new), b.sonra.map(Durum::new));
        let onek = onekler(b.actions, b.once);
        let Some(son) = onek.iter().flatten().last().copied() else {
            if b.hata.is_none() {
                self.gordu(b.sonra);
            }
            return None;
        };
        if b.fren {
            self.son = SonAdim::Hata;
            return None;
        }
        if let Some((i, e)) = b.hata {
            self.son = match e {
                Error::Timeout | Error::Os(_) => SonAdim::Belirsiz,
                _ => SonAdim::Hata,
            };
            sonra.into_iter().for_each(|d| self.gorundu(d));
            return self.hata_say(onek.get(i).copied().flatten()?, once.map_or(0, |d| d.liste), e);
        }
        let Some(s) = sonra else {
            self.son = SonAdim::Gorulmedi;
            return None;
        };
        let yeni_liste = !self.listeler.contains(&s.liste);
        let (Some(o), Some(t)) = (once.and_then(|d| d.tam), s.tam) else {
            // Goruntu ozeti yok: degisip degismedigi soylenemez.
            self.son = if s.dolu || s.tam.is_some() { SonAdim::Goruldu } else { SonAdim::Gorulmedi };
            if yeni_liste && s.dolu {
                self.sayaclari_sil();
            }
            self.gorundu(s);
            return None;
        };
        let yeni = !self.ekranlar.contains(&t);
        self.gorundu(s);
        let adimlar = || b.actions.iter().filter(|a| !matches!(a, Action::Wait { .. }));
        self.son = SonAdim::Goruldu;
        if adimlar().all(ses_tusu) {
            return None;
        }
        let liste = once.map_or(0, |d| d.liste);
        // Tuval ve oyunda liste hep aynidir; yalniz listedeki ogeye yapilan is listeyle olculur.
        let ogeye = s.dolu
            && !yeni_liste
            && adimlar().all(|a| matches!(a, Action::ClickElement { .. } | Action::SetText { .. }));
        if yeni && !(ogeye && b.hareketli) {
            // Tiklama ve acmada yalniz pikselin degismesi yetmez: dalga efekti ve video da degistirir.
            let klavye = adimlar().all(|a| matches!(a, Action::Key { .. } | Action::Type { .. } | Action::Scroll { .. }));
            let temiz = |x: &Snapshot| {
                let (o, w) = b.once.map_or((&[][..], None), |o| (&o.elements[..], o.window.as_ref()));
                !sorun_belirdi(o, w, &x.elements, x.window.as_ref()) && (adimlar().count() == 1 || son_adim_baslikta(b.actions, b.once, x))
            };
            self.kesin = s.dolu && (yeni_liste || klavye && !b.hareketli) && b.sonra.is_some_and(temiz);
            self.sayaclari_sil();
            return None;
        }
        let mut z = 0;
        if ogeye {
            let n = self.zayif.entry((liste, son)).or_default();
            *n += if yeni { 1 } else { 2 };
            z = *n;
        }
        let (mut n, mut dongu) = (0, false);
        if !yeni {
            let x = self.guclu.entry((o, son)).or_default();
            *x = (x.0 + 1, o != t);
            (n, dongu) = *x;
            // Gorulmus bir ekrana donmek tek basina bosa adim degildir (yukari kaydirma).
            if o == t || n >= AYNI {
                self.bos += 1;
            }
            let bilinen = b.sonra.is_some_and(|s| adimlar().last().is_some_and(|a| belli(a, s)));
            if o == t && !bilinen {
                self.son = SonAdim::Etkisiz;
            }
        }
        if self.tekrar == Tekrar::Evet {
            return None;
        }
        match () {
            _ if self.bos >= BOS => Some(("ilerlemesiz_uyari", UYARI_BOS)),
            _ if n >= AYNI && dongu => Some(("dongu_uyari", UYARI_DONGU)),
            _ if n >= AYNI || z >= ZAYIF - 1 => Some(("tekrar_uyari", UYARI)),
            _ => None,
        }
    }

    fn hata_say(&mut self, k: u64, liste: u64, e: &Error) -> Option<(Kod, &'static str)> {
        let neden = match e {
            Error::Stopped | Error::Paused => return None,
            Error::Blocked(m) if m == CANCELLED => return None,
            // Yalniz eski numara verilmis: yeni ekranla ayni adim dogrudur.
            Error::Stale(m) if reason(m) == Reason::Id => return None,
            Error::Stale(m) => reason(m).code(),
            _ => "",
        };
        self.bos += 1;
        let tur = ozet((std::mem::discriminant(e), neden));
        let x = self.hatalar.entry(k).or_insert((liste, vec![]));
        if x.0 != liste {
            *x = (liste, vec![]);
        }
        let n = match x.1.iter_mut().find(|y| y.0 == tur) {
            Some(y) => {
                y.1 += 1;
                y.1
            }
            None => {
                x.1.push((tur, 1));
                1
            }
        };
        match () {
            _ if self.bos >= self.sinir(BOS) => Some(("ilerlemesiz_uyari", UYARI_BOS)),
            _ if n >= AYNI => Some(("hata_uyari", UYARI_HATA)),
            _ => None,
        }
    }

    /// Yalniz bakildi ya da beklendi.
    fn gordu(&mut self, s: Option<&Snapshot>) {
        let Some(d) = s.map(Durum::new) else { return };
        let yeni_liste = !self.listeler.contains(&d.liste);
        let yeni = yeni_liste || d.tam.is_some_and(|t| !self.ekranlar.contains(&t));
        if yeni_liste {
            self.sayaclari_sil();
        }
        self.gorundu(d);
        self.son = match self.son {
            SonAdim::Gorulmedi | SonAdim::Belirsiz => SonAdim::Goruldu,
            SonAdim::Etkisiz if yeni => SonAdim::Goruldu,
            s => s,
        };
    }

    // ---- gonderim ----

    /// `neden`: guvenlik kapisinin onay nedeni.
    pub fn gonderim(&self, a: &Action, neden: &str, w: Option<&WindowInfo>, hedef: Option<&Element>, odak: Option<&Element>, s: Option<&Snapshot>) -> Option<Gonderim> {
        let tur = geri_alinmaz(a, neden, odak.is_some_and(|e| !e.name.trim().is_empty()))?;
        let w = w?;
        let yol = match a {
            Action::ClickElement { .. } | Action::ClickPoint { .. } => ozet(sade(&hedef?.name)),
            _ => ENTER,
        };
        let icerik = match (tur, a) {
            (Tur::Silme, _) => None,
            (_, Action::Type { text } | Action::SetText { text, .. }) => Some(sade(text)),
            // Bir daha yazmadan yeniden Enter: son gonderilenin tekrari sayilir.
            _ => self.bekleyen.clone().or_else(|| {
                self.gonderilen.back().filter(|k| !k.ara && k.g.hwnd == w.hwnd).and_then(|k| k.g.icerik.clone())
            }),
        };
        Some(Gonderim {
            tur,
            yol,
            hwnd: w.hwnd,
            exe: exe_key(&w.exe),
            baslik: baslik(&w.title),
            icerik,
            eylem: anahtar(a, s),
            ekran: s.and_then(|s| Durum::new(s).tam),
        })
    }

    /// Ajan tarayicisinda pencerenin yerini sekme ile site, piksellerin yerini sayfanin ve formun ozeti tutar.
    pub fn dis_gonderim(&self, a: &Action, neden: &str, site: &str, w: &WindowInfo, hedef: Option<&Element>, odak: Option<&Element>, iz: &crate::dis::Iz) -> Option<Gonderim> {
        let w = WindowInfo { hwnd: iz.sekme as isize, ..w.clone() };
        let g = self.gonderim(a, neden, Some(&w), hedef, odak, None)?;
        // Silmede siradaki oge ayni gorunur: sayfa degistiyse baska bir is sayilir. Dolu formda ise form.
        let ekran = iz.form.filter(|_| g.tur == Tur::Gonderme).unwrap_or(iz.sayfa);
        let ad = hedef.or(odak).map(|e| (&e.role, &e.name));
        Some(Gonderim { exe: "ajan tarayicisi".into(), baslik: site.into(), eylem: Some(ozet((ad, kind(a)))), ekran: Some(ekran), ..g })
    }

    pub fn gecit(&self, g: &Gonderim) -> Gecit {
        match self.tekrar_gecidi(g) {
            Gecit::Serbest if self.emin_degil => Gecit::Sor(EMIN_DEGIL),
            r => r,
        }
    }

    fn tekrar_gecidi(&self, g: &Gonderim) -> Gecit {
        if self.tekrar == Tekrar::Evet {
            return Gecit::Serbest;
        }
        let yumusat = |c| match c {
            Gecit::Dur(_) if !self.gorevli || self.tekrar == Tekrar::Belki => Gecit::Sor(YINE_GONDER),
            c => c,
        };
        for k in self.gonderilen.iter().rev() {
            let r = &k.g;
            if r.exe != g.exe || r.baslik != g.baslik || r.tur != g.tur {
                continue;
            }
            if g.icerik.is_none() {
                // Ekran degistiyse siradaki oge silinmek isteniyor olabilir.
                if !k.ara && r.hwnd == g.hwnd && r.eylem == g.eylem && g.ekran.is_some() && r.ekran == g.ekran {
                    return yumusat(Gecit::Dur(GONDERILMIS));
                }
                continue;
            }
            if r.icerik != g.icerik {
                continue;
            }
            let baska = self.gezinti.iter().any(|x| !k.gezinti.iter().any(|y| akraba(x, y)));
            // Ikisinde de alici/arama yazilmis ve farkliysa baska birine gidiyor.
            if baska && !k.gezinti.is_empty() {
                continue;
            }
            return yumusat(match k.ara || baska || r.yol != g.yol || r.hwnd != g.hwnd {
                true => Gecit::Sor(YINE_GONDER),
                false => Gecit::Dur(GONDERILMIS),
            });
        }
        Gecit::Serbest
    }

    /// Yazma hata verdi ama metin alana gitmis olabilir: sonraki Enter onceki mesajin tekrari sayilmasin.
    pub fn yazilmis_olabilir(&mut self, gorev: u64, a: &Action) {
        if let (true, Action::Type { text } | Action::SetText { text, .. }) = (gorev == self.gorev, a) {
            self.bekleyen = Some(sade(text));
        }
    }

    /// Adim yapildi; `g` varsa geri alinamaz olandi.
    pub fn yapildi(&mut self, gorev: u64, a: &Action, hedef: Option<&Element>, g: Option<Gonderim>) {
        if gorev != self.gorev {
            return;
        }
        if let Some(g) = g {
            self.gonderdi = true;
            // Araya baska bir gonderim girdi: oncekiler artik kesin tekrar degildir.
            if self.gonderilen.back().is_some_and(|k| k.g.icerik != g.icerik) {
                self.gonderilen.iter_mut().for_each(|k| k.ara = true);
            }
            if self.gonderilen.len() == EN_COK_KAYIT {
                self.gonderilen.pop_front();
            }
            self.bekleyen = None;
            self.gonderilen.push_back(Kayit { g, gezinti: std::mem::take(&mut self.gezinti), ara: false });
            return;
        }
        if let Action::Type { text } | Action::SetText { text, .. } = a {
            let t = sade(text);
            if let Some(b) = self.bekleyen.replace(t.clone()).filter(|b| *b != t && !b.is_empty()) {
                self.gezinti.push(b);
                if self.gezinti.len() > EN_COK_KAYIT {
                    self.gezinti.remove(0);
                }
            }
        }
        if !yerinde(a, hedef) {
            self.gonderilen.iter_mut().for_each(|k| k.ara = true);
        }
    }

    /// Ayni metni yeniden yazip gondermeye kalkan parti, metin kutuya hic yazilmadan durdurulur.
    fn zaten_gonderildi(&self, s: Option<&Snapshot>, actions: &[Action]) -> bool {
        let (Some(s), Some(k)) = (s, self.gonderilen.back()) else { return false };
        let Some(w) = &s.window else { return false };
        if !self.gorevli || self.tekrar != Tekrar::Hayir || k.ara || k.g.icerik.is_none() {
            return false;
        }
        if k.g.hwnd != w.hwnd || k.g.baslik != baslik(&w.title) || !self.gezinti.is_empty() {
            return false;
        }
        let mut metin = None;
        for a in actions {
            let hedef = match a {
                Action::ClickElement { no, .. } => oge(Some(s), *no),
                _ => None,
            };
            let mut gonderir = false;
            match a {
                Action::Type { text } | Action::SetText { text, .. } => {
                    metin = Some(sade(text));
                    gonderir = k.g.yol == ENTER && text.contains(['\n', '\r']);
                }
                Action::Key { combo } => gonderir = k.g.yol == ENTER && matches!(tus_adi(combo).as_str(), "enter" | "ctrl+enter"),
                Action::ClickElement { .. } => gonderir = hedef.is_some_and(|e| ozet(sade(&e.name)) == k.g.yol),
                _ => {}
            }
            if gonderir {
                // Metni yeniden yazmadan gonderme, asil adimda odaga gore degerlendirilir.
                return metin.is_some() && metin == k.g.icerik;
            }
            if !yerinde(a, hedef) {
                return false;
            }
        }
        false
    }
}

/// Bu adim baska bir sohbete ya da kayda goturmus olamaz.
fn yerinde(a: &Action, hedef: Option<&Element>) -> bool {
    match a {
        Action::Wait { .. } | Action::Type { .. } | Action::SetText { .. } | Action::Scroll { .. } => true,
        Action::Key { combo } => {
            matches!(tus_adi(combo).as_str(), "ctrl+a" | "delete" | "backspace" | "esc" | "home" | "end") || ses_tusu(a)
        }
        Action::ClickElement { .. } | Action::ClickPoint { .. } => {
            hedef.is_some_and(|e| matches!(e.role.as_str(), "field" | "combobox"))
        }
        _ => false,
    }
}

const VERI_NEDENI: &str = "Bu işte dosya ya da komut çıktısı okundu; uzun adres o içeriği dışarı taşıyabilir";

/// Duz bir site adresi degil: sorgu, uzun yol ya da uzun alan adi veri tasiyabilir.
fn veri_tasir(url: &str) -> bool {
    let kalan = url.split_once("://").map_or(url, |x| x.1);
    let (alan, yol) = kalan.split_at(kalan.find(['/', '?', '#']).unwrap_or(kalan.len()));
    kalan.contains(['?', '#', '%']) || alan.len() > 40 || yol.len() > 60
}

/// Adres cubugunda acilacak metin mi? Tarayici semasiz adresi de, icinde bosluk olan sorguyu da acar.
fn adres_gibi(t: &str) -> bool {
    let sema = ["https:", "http:"].iter().find(|s| t.get(..s.len()).is_some_and(|b| b.eq_ignore_ascii_case(s)));
    let kalan = t[sema.map_or(0, |s| s.len())..].trim_start_matches(['/', '\\']);
    let ilk = kalan.split_whitespace().next().unwrap_or_default();
    let ayrac = ilk.trim_end_matches(['?', '#', '%']).find(['/', '?', '#', '\\']);
    if ayrac.is_none() && ilk.len() < kalan.len() {
        // "node.js #1 hatasi": adres degil, yazi.
        return false;
    }
    let sunucu = ilk[..ayrac.unwrap_or(ilk.len())].rsplit('@').next().unwrap_or_default();
    let sunucu = sunucu.split(':').next().unwrap_or_default();
    let parcalar: Vec<&str> = sunucu.trim_end_matches('.').split('.').collect();
    let ad = |p: &&str| !p.is_empty() && p.chars().all(|c| c.is_alphanumeric() || matches!(c, '-' | '_'));
    let uzanti = parcalar.last().is_some_and(|u| u.chars().count() > 1 && u.starts_with(char::is_alphabetic));
    let ip = parcalar.len() == 4 && parcalar.iter().all(|p| p.parse::<u8>().is_ok());
    sema.is_some() || parcalar.len() > 1 && parcalar.iter().all(|p| ad(p)) && (uzanti || ip)
}

fn baslik(t: &str) -> String {
    t.chars().filter(|c| c.is_alphabetic()).flat_map(char::to_lowercase).collect()
}

const ADIM_ARACLARI: [&str; 10] =
    ["tikla", "yaz", "tus", "kaydir", "surukle", "adimlar", "uygulama_ac", "adres_ac", "pencere_sec", "bekle"];
/// `tarayici` kendi adimini `dis_bitti` ile bildirir.
const BAKAN_ARACLAR: [&str; 7] = ["ekrani_gor", "pencereler", "durum", "dosya_oku", "ekrana_ciz", "cizimi_temizle", "tarayici"];

const BITIS_KORUMASI: Duration = Duration::from_secs(20);

#[derive(Default)]
pub(crate) struct Bitis {
    acik: bool,
    aday: Option<String>,
    soylenen: Option<(String, Instant)>,
}

impl Engine {
    /// Kullanicinin yeni istegi. Acik tutulan model sureci ayni oturumla surdugunden sinir yalniz buradan bilinir.
    pub fn yeni_gorev(&self, tekrar: Tekrar) {
        lock(&self.fren).yeni_gorev(tekrar);
    }

    /// Kullanici yeni bir sey istedi: onceki "hayir" bu istegi baglamaz. Modelsiz isler gorev numarasini artirmaz.
    pub fn yeni_istek(&self) {
        *lock(&self.ret) = None;
    }

    /// Bu gorevdeki her gonderim, siradan olsa bile kullaniciya sorulur. `yeni_gorev` kaldirir.
    pub fn gonderimi_sor(&self, sor: bool) {
        lock(&self.fren).emin_degil = sor;
    }

    /// Yarida kesilen is suruyor: gonderilmis olanlar hatirlanir, sayaclar ve kanit bastan baslar.
    pub fn gorev_surdur(&self) {
        let mut f = lock(&self.fren);
        f.sayaclari_sil();
        f.gorev += 1;
        (f.emin_degil, f.arac, f.son, f.iz_yok) = (false, 0, SonAdim::Yok, true);
    }

    /// Is guclu modele gecti: gonderilenler ve denenenler kalir, yalniz toplam sinirda pay acilir.
    pub fn gorev_devri(&self) {
        let mut f = lock(&self.fren);
        f.bos = f.bos.min(BOS - DEVIR_PAYI);
    }

    pub fn kanit(&self) -> Kanit {
        let f = lock(&self.fren);
        Kanit { arac: f.arac, son: f.son }
    }

    /// Son cagri isi gorunur bicimde ilerletti ve bu gorevde geri alinamaz adim yok.
    pub(crate) fn kesin_oldu(&self) -> bool {
        let f = lock(&self.fren);
        f.gorevli && f.kesin && !f.gonderdi && f.son == SonAdim::Goruldu
    }

    /// Onay istenen is sorulmadan yinelenmez.
    pub(crate) fn iz_birak(&self) {
        lock(&self.fren).iz_yok = true;
    }
    pub(crate) fn iz_ekle(&self, gorev: u64, once: Option<&Snapshot>, actions: &[Action], hata: bool, gitti: bool) {
        let mut f = lock(&self.fren);
        if f.gorev != gorev || !f.gorevli || f.iz_yok || !gitti {
            return;
        }
        if hata || matches!(f.son, SonAdim::Etkisiz) || f.iz.len() == IZ_SINIRI {
            (f.iz_yok, f.iz) = (true, vec![]);
            return;
        }
        f.iz.push(IzParti {
            window: once.and_then(|o| o.window.clone()),
            elements: once.map_or(vec![], |o| o.elements.clone()),
            actions: actions.iter().filter(|a| !matches!(a, Action::Wait { .. })).cloned().collect(),
        });
    }
    /// Is, sonucu ekranda gorulen son adimla bittiyse (`bitis`) ve adimlari yeniden yapilabilirse kaydi.
    pub fn gorev_izi(&self) -> Option<GorevIzi> {
        let (son, bitince) = (self.son_bakis()?, self.bitis()?);
        let f = lock(&self.fren);
        if f.iz_yok || f.gonderdi || f.iz.is_empty() || f.son != SonAdim::Goruldu {
            return None;
        }
        Some(GorevIzi { partiler: f.iz.clone(), bitince, window: son.window.clone(), elements: son.elements.clone() })
    }

    /// Modelin `bitince` cumlesi bundan sonra kabul edilir; onceki isin cumlesi silinir.
    pub fn bitis_ac(&self) {
        *lock(&self.bitis) = Bitis { acik: true, ..Default::default() };
    }
    /// Bu isin bittigini bildiren cumle beklenmez; araclar serbesttir.
    pub fn bitis_kapat(&self) {
        *lock(&self.bitis) = Bitis::default();
    }
    /// Isi bitiren adim basariyla yapildiysa kullaniciya soylenecek cumle.
    pub fn bitis(&self) -> Option<String> {
        lock(&self.bitis).soylenen.as_ref().map(|x| x.0.clone())
    }
    pub(crate) fn bitis_aday(&self, metin: String) -> bool {
        let mut b = lock(&self.bitis);
        if b.acik {
            b.aday = Some(metin);
        }
        b.acik
    }
    pub(crate) fn bitis_kesinles(&self) {
        let mut b = lock(&self.bitis);
        if let Some(m) = b.aday.take() {
            (b.soylenen, b.acik) = (Some((m, Instant::now())), false);
        }
    }
    /// Is bitti dendi: ayni modelin gec kalan cagrisi ekrana dokunmasin.
    pub(crate) fn bitti_mi(&self) -> bool {
        lock(&self.bitis).soylenen.as_ref().is_some_and(|x| x.1.elapsed() < BITIS_KORUMASI)
    }

    /// Sure gunlugune yalniz sabit kod yazar.
    pub fn fren_yaz(&self, kod: &'static str) {
        self.log.fren(kod);
    }

    pub(crate) fn son_bakis(&self) -> Option<Arc<Snapshot>> {
        lock(&self.state).latest.clone()
    }

    pub(crate) fn fren_gordu(&self) {
        let s = self.son_bakis();
        lock(&self.fren).gordu(s.as_deref());
    }

    /// Dosya okunduktan sonra modelin yazdigi adres o icerigi disari tasiyabilir.
    pub(crate) fn veri_cikisi(&self, a: &Action) -> Option<String> {
        let tasir = match a {
            Action::OpenUrl { url } => veri_tasir(url),
            Action::Type { text } | Action::SetText { text, .. } => {
                let t = text.trim();
                adres_gibi(t) && veri_tasir(t)
            }
            _ => false,
        };
        (tasir && lock(&self.fren).okudu).then(|| VERI_NEDENI.into())
    }

    /// Ajan tarayicisindaki adimin sonu. Yalniz bakan islemler onceki adimin sonucunu aciklamis sayilmaz.
    pub(crate) fn dis_bitti(&self, gorev: u64, son: SonAdim) {
        let mut f = lock(&self.fren);
        if f.gorev == gorev {
            f.biten += 1;
            f.son = son;
        }
    }

    pub(crate) fn fren_sayisi(&self) -> u64 {
        lock(&self.fren).biten
    }

    /// `once`: cagridan onceki `fren_sayisi`.
    pub(crate) fn arac_bitti(&self, ad: &str, once: u64, hata: bool) {
        let mut f = lock(&self.fren);
        f.arac += 1;
        // Dosya, komut ve tarayici sonucu her seferinde baska olabilir.
        f.iz_yok |= !ADIM_ARACLARI.contains(&ad) && !matches!(ad, "ekrani_gor" | "pencereler" | "durum" | "ekrana_ciz" | "cizimi_temizle");
        f.okudu |= !hata && matches!(ad, "dosya_oku" | "komut_calistir");
        if ADIM_ARACLARI.contains(&ad) {
            // Motora hic ulasmayan (bozuk ya da eski numarali) adim.
            if hata && f.biten == once {
                f.son = SonAdim::Hata;
            }
        } else if !BAKAN_ARACLAR.contains(&ad) {
            // Komut gibi araclarda cikti kanittir.
            f.son = if hata { SonAdim::Hata } else { SonAdim::Goruldu };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tusun_obur_adlari_ayni_tustur() {
        for (a, b) in [("Boşluk", "space"), ("RETURN", "enter"), ("shift + control + S", "ctrl+shift+s"), ("Giriş", "enter"), ("SİL", "delete"), ("Volume_Up", "volumeup"), ("ctrl++", "ctrl++"), ("-", "-")] {
            assert_eq!(tus_adi(a), b);
        }
        assert_ne!(tus_adi("a"), tus_adi("b"));
    }

    #[test]
    fn semasiz_adres_de_veri_tasir() {
        for t in ["https://a.com/?q=x", "a.com/?q=gizli", "www.a.com/#x", "a.com/?q=gizli metin burada", "HTTPS:a.com?x=1", "u@a.co:80/?q=1", "1.2.3.4/?q=1", "xn--a.com/%41"] {
            assert!(adres_gibi(t) && veri_tasir(t), "{t}");
        }
        for t in ["a.com", "rapor.pdf?", "Nasılsın?", "evet/hayır?", "%50 indirim", "3.5/4 #1", "node.js #1 hatası", "foo.bar(x)?", "Selam. Nasılsın?", "C:\\a.b\\c#d"] {
            assert!(!(adres_gibi(t) && veri_tasir(t)), "{t}");
        }
    }
}
