//! Modelin basardigi isi hatirlar: ayni ya da ayni anlama gelen soz yeniden gelince adimlar modele sorulmadan yinelenir.
//!
//! Yalniz hedefi adiyla bulunan, onay istemeyen ve sonucu ekranda gorulen isler saklanir. Ekrandaki yazilar
//! dosyaya ozet olarak yazilir. Bir hedef bulunmazsa ya da sonuc tutmazsa is modele doner.
use guvenlik::fold;
use motor::{Cancel, Engine, GorevIzi, Observation, ObserveOptions};
use ortak::*;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

mod benzer;

const EN_COK: usize = 200;
const EN_COK_ADIM: usize = 12;
/// "yanlış yaptın" bu surede son hatirlanan ise baglanir.
const TAZE: Duration = Duration::from_secs(120);
const ILK_BEKLE: Duration = Duration::from_millis(500);
const ARA_BEKLE: Duration = Duration::from_secs(4);
const SON_BEKLE: Duration = Duration::from_secs(3);
const YOKLA: Duration = Duration::from_millis(100);
pub const YAPILDI: &str = "Bu isteğin daha önce işe yarayan adımları Ajan tarafından az önce yinelendi ama sonucu görülemedi; bir kısmı yapılmış olabilir. Yinelemeden önce ekrana bak.";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Hedef {
    rol: String,
    ad: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
enum Adim {
    Tikla(Hedef, u8),
    /// Arama ya da adres kutusu.
    Doldur(Hedef, String),
    Yaz(String),
    Tus(String),
    Kaydir(i32, i32),
    Uygulama(String),
    Adres(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Parti {
    exe: String,
    /// Ilk yazi ya da Enter odaktaki kutuya gidiyorsa o kutu.
    odak: Option<Hedef>,
    adimlar: Vec<Adim>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Is {
    istek: String,
    partiler: Vec<Parti>,
    exe: String,
    /// Is baslikta gorunduyse baslik; yoksa beliren adlardan biri aranir.
    baslik: Option<u64>,
    yeni: Vec<u64>,
    cumle: String,
}

#[derive(Debug, PartialEq)]
pub enum Son {
    Bitti(String),
    Modele,
}

static SON_IS: Mutex<Option<(Is, Instant)>> = Mutex::new(None);
static KILIT: Mutex<()> = Mutex::new(());

/// Surumden surume degismeyen ozet (FNV-1a).
fn ozet(s: &str) -> u64 {
    fold(s.trim()).bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3))
}
/// Bildirim sayisi ve bellek bilgisi basligi degistirmesin.
fn baslik_ozeti(w: &WindowInfo) -> u64 {
    ozet(&w.title.chars().filter(|c| !c.is_ascii_digit()).collect::<String>())
}

fn sozcukler(s: &str) -> Vec<String> {
    fold(s).split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(String::from).collect()
}
fn anahtar(istek: &str) -> String {
    sozcukler(istek).join(" ")
}

/// "açar mısın?" soru degil ricadir.
fn ricadan(istek: &str) -> &str {
    let s = istek.trim_end();
    s.strip_suffix('?').filter(|k| benzer::rica_mi(&sozcukler(k))).unwrap_or(istek)
}
/// "şu haber sayfasını aç": ad acikca soylenmisse "şu" dolgudur. "su faturası" ve "şu sayfayı aç" oldugu gibi kalir.
fn susuz(istek: &str) -> String {
    let v: Vec<&str> = istek.split_whitespace().collect();
    let dolgu = |i: usize| matches!(v[i], "şu" | "Şu" | "ŞU") && v.len() > i + 3 && !["an", "anda", "anki", "andaki"].contains(&fold(v[i + 1]).as_str());
    (0..v.len()).filter(|&i| !dolgu(i)).map(|i| v[i]).collect::<Vec<_>>().join(" ")
}

/// Ayni soz her zaman ayni isi mi ister? "bunu aç", "yarını göster" ve "ne yazıyor" istemez.
fn uygun_istek(istek: &str) -> bool {
    const TAM: &[&str] = &[
        "bu", "su", "o", "bunu", "sunu", "onu", "buna", "suna", "ona", "bunun", "onun", "bunlari", "onlari", "burada", "buradaki", "orada", "oradaki", "ilk", "son", "en", "ust",
        "alt", "ustteki", "alttaki", "yeni", "eski", "diger", "oteki", "ayni", "yine", "tekrar", "gene", "dun", "dunku", "az", "once", "deminki", "rastgele",
        "ne", "neler", "kac", "nedir", "neden", "niye", "nasil", "kim", "hangi", "hangisi", "nerede", "var", "yok", "mi", "mu", "evet", "hayir", "oku", "say", "yaz", "yazar",
        "yazsana", "yazip", "not", "ode", "sms", "dm", "devam", "bak", "secili", "sol", "sag", "orta", "solda", "sagda", "ortada", "altta", "ustte", "soldan", "sagdan", "alttan", "ustten",
        "mac", "maci", "macini", "sali", "cuma", "pazar", "gelecek", "gecen", "baska", "baskasi", "baskasini", "farkli", "obur", "oburu", "oburunu", "gunun", "haftanin",
    ];
    const KOK: &[&str] = &[
        "asagi", "yukari", "soldaki", "sagdaki", "ortadaki", "bastaki", "sondaki", "yandaki", "aradaki", "siradaki", "bura", "sura", "orada", "oraya", "orayi", "bunlar", "sunlar", "onlar",
        "ayni", "devam", "kaldig", "izledig", "dinledig", "izlemedig", "dinlemedig", "okumadig", "onumuzdeki", "baktig", "actig", "canli", "populer", "aksam", "sabah", "ogle", "gece", "pazartesi", "carsamba", "persembe", "cumartesi",
        "bugun", "yarin", "simdi", "sonraki", "onceki", "guncel", "haftaki", "aydaki", "ikinci", "ucuncu", "birinci", "ozetle", "anlat", "soyle", "listele", "acikla", "karsilastir", "hesapla", "cevir", "mesaj",
        "gonder", "sil", "satin", "siparis", "odeme", "sifre", "parola", "onayla", "mail", "eposta", "posta", "giris", "kaydol", "uye", "paylas", "begen", "yorum", "abone",
        "ekle", "kaldir", "kapat", "ilet", "cevapla", "yanitla", "indir", "yukle", "kur", "banka", "transfer", "havale", "cikis", "degistir", "iptal", "yapistir",
    ];
    let v = sozcukler(istek);
    // "yeni sekmede hava durumu ara" her seferinde ayni istir.
    let acan = |i: usize| v[i] == "yeni" && v.get(i + 1).is_some_and(|w| w.starts_with("sekme") || w.starts_with("pencere"));
    v.len() >= 2
        && istek.chars().count() <= 120
        // "4. videoyu", "beşinci sonucu": sira degisir.
        && !v.iter().any(|w| w.contains(|c: char| c.is_ascii_digit()) || w.contains("inci") || w.contains("uncu"))
        && !istek.contains(['?', '\n', '"', '“'])
        // Anahtara yalniz harfler girer: "C++ dersi" ile "C dersi", emojileri ayri iki liste karismasin.
        && fold(istek).chars().all(|c| c.is_alphanumeric() || c.is_whitespace() || ".,!:;…'’‘()/-–".contains(c))
        && !istek.trim_start().starts_with('/')
        && !crate::gecmis::gizli_mi(istek)
        && !v.iter().enumerate().any(|(i, w)| (TAM.contains(&w.as_str()) && !acan(i)) || KOK.iter().any(|k| w.starts_with(k)))
}

fn arama_kutusu(rol: &str, ad: &str) -> bool {
    let v = sozcukler(ad);
    matches!(rol, "field" | "combobox") && v.iter().any(|w| ["ara", "arama", "arayin", "search", "adres", "address", "url"].contains(&w.as_str()))
}

fn hedef(l: &[Element], no: u32) -> Option<Hedef> {
    let x = l.iter().find(|x| x.no == no)?;
    let ayni = |y: &&Element| y.role == x.role && fold(&y.name) == fold(&x.name);
    // Ac-kapa dugmesi yinelenince geri doner.
    let olur = !x.password && x.name.trim().chars().count() >= 2 && !crate::hazir::riskli(&x.name) && !x.acts.contains(&ElementAct::Toggle) && x.role != "checkbox";
    (olur && l.iter().filter(ayni).count() == 1).then(|| Hedef { rol: x.role.clone(), ad: ozet(&x.name) })
}

/// Motorun kaydini yinelenebilir adimlara cevirir; tek bir adim bile uymazsa is saklanmaz.
fn cevir(istek: &str, iz: &GorevIzi) -> Option<Is> {
    let istek = ricadan(istek);
    if !uygun_istek(istek) || crate::gecmis::gizli_mi(&iz.bitince) || iz.partiler.iter().map(|p| p.actions.len()).sum::<usize>() > EN_COK_ADIM {
        return None;
    }
    let metin = |t: &str| (!t.contains(['\n', '\r']) && t.chars().count() <= 200 && !crate::gecmis::gizli_mi(t)).then(|| t.to_string());
    let mut partiler = vec![];
    // Acilan pencere beklenmeden ayni partide gelen tus o an ondeki pencereye gider.
    if iz.partiler.iter().any(|p| p.actions.iter().rev().skip(1).any(|a| matches!(a, Action::OpenApp { .. } | Action::OpenUrl { .. }))) {
        return None;
    }
    for p in &iz.partiler {
        let exe = p.window.as_ref().map_or(String::new(), |w| w.exe.to_lowercase());
        // Yazinin arama ya da adres kutusuna gittigi bilinmeli; Enter baska yerde mesaj gonderebilir.
        let odakta = p.elements.iter().find(|x| x.focused && !x.password && arama_kutusu(&x.role, &x.name));
        let (mut arama, mut odak, mut acik) = (odakta.is_some(), None, false);
        let mut yazildi = false;
        let mut adimlar = vec![];
        for a in &p.actions {
            // Kutuyu bu parti kendisi actiysa odak aranmaz.
            match a {
                Action::Type { .. } if !acik => odak = Some(hedef(&p.elements, odakta?.no)?),
                Action::ClickElement { .. } | Action::SetText { .. } => acik = true,
                Action::Key { combo } => acik |= ["ctrl+t", "ctrl+l", "ctrl+f"].contains(&combo.to_lowercase().replace(' ', "").as_str()),
                _ => {}
            }
            adimlar.push(match a {
                Action::ClickElement { no, button: Button::Left, count } => {
                    let x = p.elements.iter().find(|x| x.no == *no)?;
                    (arama, yazildi) = (arama_kutusu(&x.role, &x.name), false);
                    Adim::Tikla(hedef(&p.elements, *no)?, *count)
                }
                Action::SetText { no, text } => {
                    let x = p.elements.iter().find(|x| x.no == *no).filter(|x| arama_kutusu(&x.role, &x.name))?;
                    (arama, yazildi) = (true, true);
                    Adim::Doldur(hedef(&p.elements, x.no)?, metin(text)?)
                }
                Action::Type { text } if arama => {
                    yazildi = true;
                    Adim::Yaz(metin(text)?)
                }
                Action::Key { combo } => {
                    let k = combo.to_lowercase().replace(' ', "");
                    match k.as_str() {
                        "enter" if arama && yazildi => (arama, yazildi) = (false, false),
                        "ctrl+t" | "ctrl+l" if crate::hazir::tarayici_mi(&exe) => (arama, yazildi) = (true, false),
                        "ctrl+f" => (arama, yazildi) = (true, false),
                        "esc" | "f5" | "home" | "end" | "pageup" | "pagedown" | "ctrl+home" | "ctrl+end" | "alt+left" | "alt+right" => (arama, yazildi) = (false, false),
                        _ => return None,
                    }
                    Adim::Tus(k)
                }
                Action::Scroll { dx, dy, at: None } => Adim::Kaydir(*dx, *dy),
                Action::OpenApp { name } => {
                    (arama, yazildi) = (false, false);
                    Adim::Uygulama(metin(name)?)
                }
                Action::OpenUrl { url } => {
                    (arama, yazildi) = (false, false);
                    Adim::Adres(metin(url)?)
                }
                _ => return None,
            });
        }
        partiler.push(Parti { exe, odak, adimlar });
    }
    let son = iz.partiler.last()?;
    let w = iz.window.as_ref()?;
    let degisti = son.window.as_ref().is_none_or(|o| baslik_ozeti(o) != baslik_ozeti(w) || o.hwnd != w.hwnd);
    let mut yeni: Vec<u64> = iz
        .elements
        .iter()
        .filter(|x| x.name.trim().chars().count() >= 3 && !x.name.contains(|c: char| c.is_ascii_digit()) && !son.elements.iter().any(|o| o.name == x.name))
        .map(|x| ozet(&x.name))
        .collect();
    let mut gorulen = std::collections::HashSet::new();
    yeni.retain(|y| gorulen.insert(*y));
    yeni.truncate(12);
    let baslik = (degisti && !w.title.trim().is_empty()).then(|| baslik_ozeti(w));
    (baslik.is_some() || !yeni.is_empty()).then(|| Is { istek: anahtar(istek), partiler, exe: w.exe.to_lowercase(), baslik, yeni, cumle: iz.bitince.clone() })
}

// --- Dosya ---

fn yol() -> Option<PathBuf> {
    Some(crate::veri_klasoru_yolu()?.join("Ajan").join("hatirlanan.json"))
}
fn oku(yol: &Path) -> Vec<Is> {
    std::fs::read(yol).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}
fn degistir<T>(yol: &Path, f: impl FnOnce(&mut Vec<Is>) -> T) -> Option<T> {
    let _k = KILIT.lock().unwrap_or_else(|e| e.into_inner());
    let _s = crate::dosya::kilitle(yol);
    let mut v = match std::fs::read(yol) {
        Ok(b) => serde_json::from_slice(&b).ok().or_else(|| crate::dosya::bozugu_sakla(yol).ok().map(|_| vec![]))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => vec![],
        Err(_) => return None,
    };
    let r = f(&mut v);
    crate::dosya::atomik_yaz(yol, serde_json::to_string(&v).ok()?).ok()?;
    Some(r)
}
fn ayni_is(a: &Is, b: &Is) -> bool {
    a.istek == b.istek && a.partiler.first().map(|p| &p.exe) == b.partiler.first().map(|p| &p.exe)
}
fn sakla(yol: &Path, is: Is) -> Option<()> {
    degistir(yol, |v| {
        v.retain(|x| !ayni_is(x, &is));
        v.push(is);
        let fazla = v.len().saturating_sub(EN_COK);
        v.drain(..fazla);
    })
}

pub fn kaydet(istek: &str, iz: &GorevIzi) {
    if let (Some(y), Some(is)) = (yol(), cevir(istek, iz)) {
        let a = is.clone();
        if sakla(&y, is).is_some() {
            taze(a);
        }
    }
}
fn taze(is: Is) {
    *SON_IS.lock().unwrap_or_else(|e| e.into_inner()) = Some((is, Instant::now()));
}

/// Bu sozle ya da ayni anlama gelen tek bir sozle kayitli isler; baslangic penceresine gore birden cok olabilir.
pub fn bul(istek: &str) -> Vec<Is> {
    aranan(istek).map_or(vec![], |a| sec(&a, yol().map_or(vec![], |y| oku(&y))))
}
fn aranan(istek: &str) -> Option<String> {
    let s = susuz(ricadan(istek));
    uygun_istek(&s).then(|| anahtar(&s))
}
fn sec(a: &str, mut v: Vec<Is>) -> Vec<Is> {
    let k = if v.iter().any(|x| x.istek == a) { Some(a.to_string()) } else { benzer::tek(a, v.iter().map(|x| x.istek.as_str())).map(String::from) };
    v.retain(|x| Some(&x.istek) == k.as_ref());
    v
}

/// "Yaptığın işleri unut" hepsini siler; "yanlış yaptın" son hatirlanani siler ve sozu isleme birakir.
pub fn soz(metin: &str) -> Option<String> {
    let v = anahtar(metin);
    if ["yaptigin isleri unut", "hatirladigin isleri unut", "hatirladiklarini unut", "ezberledigin isleri unut"].contains(&v.as_str()) {
        let n = yol().and_then(|y| degistir(&y, |v| std::mem::take(v).len()));
        return Some(match n {
            Some(0) => "Hatırladığım bir iş yok.".into(),
            Some(n) => format!("{n} işi unuttum; bundan sonra yeniden Claude'a soracağım."),
            None => "Hatırladıklarım silinemedi.".into(),
        });
    }
    let yanlis = ["yanlis", "oyle degil", "olmadi", "onu demedim", "bunu demedim", "bu degil", "hayir"].iter().any(|k| v == *k || v.starts_with(&format!("{k} ")));
    // Araya baska soz girdiyse sonraki "hayır" bu isin duzeltmesi degildir.
    let son = SON_IS.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let (true, Some((a, _)), Some(y)) = (yanlis, son.filter(|(_, t)| t.elapsed() < TAZE), yol()) {
        unut(&y, &a);
    }
    None
}
/// Ayni sozun baska programdaki kaydi kalir.
fn unut(yol: &Path, is: &Is) {
    degistir(yol, |v| v.retain(|x| !ayni_is(x, is)));
}

// --- Yineleme ---

fn bul_oge(o: &Observation, h: &Hedef) -> Option<u32> {
    let mut b = o.elements.iter().filter(|x| x.role == h.rol && x.enabled && !x.password && ozet(&x.name) == h.ad);
    b.next().filter(|_| b.next().is_none()).map(|x| x.no)
}
fn on_exe(o: &Observation) -> String {
    o.window.as_ref().map_or(String::new(), |w| w.exe.to_lowercase())
}
fn acar(a: Option<&Adim>) -> bool {
    matches!(a, Some(Adim::Uygulama(_) | Adim::Adres(_)))
}

/// Partinin butun hedefleri bu ekranda varsa eylemleri.
fn hazirla(p: &Parti, o: &Observation) -> Option<Vec<Action>> {
    if !acar(p.adimlar.first()) && on_exe(o) != p.exe {
        return None;
    }
    if let Some(h) = &p.odak {
        let no = bul_oge(o, h)?;
        o.elements.iter().find(|x| x.no == no && x.focused)?;
    }
    p.adimlar
        .iter()
        .map(|a| {
            Some(match a {
                Adim::Tikla(h, n) => Action::ClickElement { no: bul_oge(o, h)?, button: Button::Left, count: *n },
                Adim::Doldur(h, t) => Action::SetText { no: bul_oge(o, h)?, text: t.clone() },
                Adim::Yaz(t) => Action::Type { text: t.clone() },
                Adim::Tus(k) => Action::Key { combo: k.clone() },
                Adim::Kaydir(dx, dy) => Action::Scroll { dx: *dx, dy: *dy, at: None },
                Adim::Uygulama(ad) => Action::OpenApp { name: ad.clone() },
                Adim::Adres(u) => Action::OpenUrl { url: u.clone() },
            })
        })
        .collect()
}

fn tuttu(is: &Is, once: &Observation, o: &Observation) -> bool {
    let gorundu = match is.baslik {
        Some(b) => o.window.as_ref().is_some_and(|w| baslik_ozeti(w) == b),
        None => {
            let var = is.yeni.iter().filter(|y| o.elements.iter().any(|x| ozet(&x.name) == **y)).count();
            var > 0 && var * 2 >= is.yeni.len()
        }
    };
    on_exe(o) == is.exe && gorundu && !motor::sorun_belirdi(&once.elements, once.window.as_ref(), &o.elements, o.window.as_ref())
}

/// `true`: en az bir adim ekrana gitmis olabilir.
pub fn yinele(e: &Engine, stop: &StopToken, adaylar: &[Is]) -> (Result<Son>, bool) {
    let mut dokundu = None;
    let r = crate::mesaj::iptalli(stop, |c| yap(e, stop, adaylar, c, &mut dokundu));
    let oynadi = dokundu.is_some();
    match (&r, dokundu) {
        (Ok(Son::Bitti(_)), Some(is)) => taze(is),
        // Adimlar artik tutmuyor: model yeniden gostersin.
        (Ok(Son::Modele), Some(is)) => {
            if let Some(y) = yol() {
                unut(&y, &is);
            }
        }
        _ => {}
    }
    (r, oynadi)
}

/// `dokundu`: en az bir adimi ekrana gitmis olabilecek kayit.
fn yap(e: &Engine, stop: &StopToken, adaylar: &[Is], c: &Cancel, dokundu: &mut Option<Is>) -> Result<Son> {
    let bak = || {
        stop.check()?;
        e.observe(&ObserveOptions { image: false, ..Default::default() })
    };
    // Bekleyerek `f`yi saglayan ilk ekran.
    let bekle = |mut o: Observation, sure: Duration, f: &dyn Fn(&Observation) -> bool| -> Result<Option<Observation>> {
        let bas = Instant::now();
        while !f(&o) {
            if bas.elapsed() >= sure {
                return Ok(None);
            }
            std::thread::sleep(YOKLA);
            o = match bak() {
                Err(Error::Stale(_) | Error::NotFound(_)) => continue,
                r => r?,
            };
        }
        Ok(Some(o))
    };
    let ilk = |o: &Observation| adaylar.iter().rev().find(|x| x.partiler.first().is_some_and(|p| hazirla(p, o).is_some())).cloned();
    let o = match bak() {
        Err(Error::Stale(_) | Error::NotFound(_)) => return Ok(Son::Modele),
        r => r?,
    };
    let Some(mut o) = bekle(o, ILK_BEKLE, &|o| ilk(o).is_some())? else { return Ok(Son::Modele) };
    let Some(is) = ilk(&o) else { return Ok(Son::Modele) };
    let mut once = o.clone();
    for p in &is.partiler {
        let Some(simdi) = bekle(o, ARA_BEKLE, &|o| hazirla(p, o).is_some())? else { return Ok(Son::Modele) };
        let Some(eylemler) = hazirla(p, &simdi) else { return Ok(Son::Modele) };
        let r = crate::mesaj::eyle(e, Some(simdi.id), eylemler.clone(), c);
        let hic = matches!(r, Err(Error::Stale(_) | Error::NotFound(_) | Error::Paused | Error::Stopped | Error::Denied | Error::Blocked(_))) && eylemler.len() == 1;
        if !hic {
            *dokundu = Some(is.clone());
        }
        o = match r {
            Ok(Some(o)) => o,
            // Pencere yeniden cizilirken okunamayabilir; sonraki bekleme yeniden bakar.
            Ok(None) => match bak() {
                Err(Error::Stale(_) | Error::NotFound(_)) => simdi.clone(),
                r => r?,
            },
            Err(x @ (Error::Paused | Error::Stopped | Error::Denied)) => return Err(x),
            Err(_) => {
                // Yeni istek gelince kesilen is, adimlari tutmayan is sayilmaz.
                stop.check()?;
                return Ok(Son::Modele);
            }
        };
        once = simdi;
    }
    Ok(match bekle(o, SON_BEKLE, &|o| tuttu(&is, &once, o))? {
        Some(_) => Son::Bitti(is.cumle.clone()),
        None => Son::Modele,
    })
}

#[cfg(test)]
#[path = "hatirla/testler.rs"]
mod testler;
#[cfg(test)]
#[path = "hatirla/benzer_testler.rs"]
mod benzer_testler;
