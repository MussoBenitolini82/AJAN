//! Ogretilen islerin bicimi, okunur ozeti ve `ogretilenler.json` dosyasi.
use crate::dosya::{atomik_yaz, json_liste, kilitle};
use guvenlik::fold;
use ortak::{Button, Element, ElementAct};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// Ogenin yeniden bulunmasina yeten kimligi.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Oge {
    pub rol: String,
    /// Bos: ogenin adi yok ya da yalniz bir kapsayici (tuval, belge, bos alan).
    pub ad: String,
}
impl Oge {
    /// Kayit ve oynatma ayni sadelestirmeyi kullanir ki karsilastirma tutsun.
    pub fn yeni(e: &Element) -> Self {
        let kap = match e.role.as_str() {
            "window" | "document" => true,
            "group" => !e.acts.iter().any(|a| *a != ElementAct::Focus),
            _ => false,
        };
        let ad = e.name.trim();
        let gizli = kap || crate::panolar::sifre_benzeri_mi(ad);
        Oge { rol: e.role.clone(), ad: if gizli { String::new() } else { ad.into() } }
    }

    pub fn anlat(&self) -> String {
        let rol = match self.rol.as_str() {
            "button" => "düğmesi",
            "field" => "alanı",
            "link" => "bağlantısı",
            "tab" => "sekmesi",
            "menuitem" => "menü öğesi",
            "checkbox" => "onay kutusu",
            "radio" => "seçeneği",
            "combobox" => "açılır listesi",
            "row" => "satırı",
            "cell" => "hücresi",
            "document" => "belge alanı",
            "text" => "yazısı",
            "image" => "resmi",
            _ => "öğesi",
        };
        match self.ad.as_str() {
            "" => format!("adsız {rol}"),
            ad => format!("“{}” {rol}", kisalt(ad, 60)),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pencere {
    /// Kucuk harf dosya adi; program kapaliysa bununla acilir.
    pub exe: String,
    pub baslik: String,
}
impl Pencere {
    pub fn program(&self) -> &str {
        self.exe.strip_suffix(".exe").unwrap_or(&self.exe)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Neden {
    Parola,
    /// Tuslarin nereye gittigi kesinlestirilemedi.
    Belirsiz,
    /// Nereye gittigi kesinlesmeyen kisayol ve yon tuslari; yazi icermez.
    Tuslar(Vec<String>),
    /// Kaydi olmayan hareket: surukleme, Ctrl ile tiklama...
    Diger(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "tur", rename_all = "snake_case")]
pub enum Adim {
    Pencere,
    /// `x`,`y` pencereye goreli; `en`,`boy` o andaki pencere boyutu.
    Tikla { oge: Oge, dugme: Button, adet: u8, x: i32, y: i32, en: i32, boy: i32 },
    Yaz { metin: String, odak: Oge },
    Tus { kombo: String, adet: u32, odak: Oge },
    Kaydir { dx: i32, dy: i32, x: i32, y: i32, en: i32, boy: i32 },
    /// Parola alani: parolanin kendisi burada asla saklanmaz, yalniz yer ve kasa anahtari tutulur.
    Parola {
        alan: Oge,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        site: Option<String>,
        kimlik: String,
    },
    /// Kaydedilmedi: oynatma burada durur, kullanici kendisi yapar.
    Elle { neden: Neden },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Kayitli {
    /// `Is::pencereler` icindeki yeri.
    #[serde(default)]
    pub p: Option<usize>,
    #[serde(flatten)]
    pub adim: Adim,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Is {
    pub ad: String,
    pub pencereler: Vec<Pencere>,
    pub adimlar: Vec<Kayitli>,
}

pub fn kisalt(s: &str, n: usize) -> String {
    let tek: String = s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    match tek.char_indices().nth(n) {
        Some((i, _)) => format!("{}…", &tek[..i]),
        None => tek,
    }
}

/// ["tab","tab","ctrl+s"] -> "Tab (2 kez), Ctrl+S"
pub fn tuslari_yaz(t: &[String]) -> String {
    let guzel = |k: &str| {
        let parca = |p: &str| {
            let mut c = p.chars();
            c.next().map_or(String::new(), |i| i.to_uppercase().chain(c).collect::<String>())
        };
        // "ctrl++": sondaki arti tusun kendisidir.
        let (on, son) = k.strip_suffix('+').map_or((k, ""), |o| (o, "+"));
        on.split('+').map(parca).collect::<Vec<_>>().join("+") + son
    };
    t.chunk_by(|a, b| a == b)
        .map(|g| match g.len() {
            1 => guzel(&g[0]),
            n => format!("{} ({n} kez)", guzel(&g[0])),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// "Kaydedilmedi" isareti olmadan baslik; `*` dosya adinda zaten bulunamaz.
pub fn sade_baslik(s: &str) -> String {
    s.replace(['*', '●', '•'], " ").split_whitespace().collect::<Vec<_>>().join(" ")
}

impl Is {
    pub fn pencere(&self, k: &Kayitli) -> Option<&Pencere> {
        self.pencereler.get(k.p?)
    }

    pub fn anlat(&self, k: &Kayitli) -> String {
        match &k.adim {
            Adim::Pencere => self.pencere(k).map_or("pencereye geç".into(), |p| {
                format!("{} penceresine geç (“{}”)", p.program(), kisalt(&p.baslik, 60))
            }),
            Adim::Tikla { oge, dugme, adet, .. } => {
                let ne = match (dugme, adet) {
                    (Button::Left, 1) => "tıkla".to_string(),
                    (Button::Left, 2) => "çift tıkla".into(),
                    (Button::Left, n) => format!("{n} kez tıkla"),
                    (Button::Right, _) => "sağ tıkla".into(),
                    (Button::Middle, _) => "orta düğmeyle tıkla".into(),
                };
                format!("{}: {ne}", oge.anlat())
            }
            Adim::Yaz { metin, .. } => format!("yaz: “{}”", kisalt(metin, 80)),
            Adim::Tus { kombo, adet: 1, .. } => format!("tuş: {kombo}"),
            Adim::Tus { kombo, adet, .. } => format!("tuş: {kombo} ({adet} kez)"),
            Adim::Kaydir { dx, dy, .. } => match (dx, dy) {
                (0, d) if *d > 0 => format!("aşağı kaydır ({d})"),
                (0, d) => format!("yukarı kaydır ({})", -d),
                (d, _) if *d > 0 => format!("sağa kaydır ({d})"),
                (d, _) => format!("sola kaydır ({})", -d),
            },
            Adim::Parola { alan, site, .. } => match site {
                Some(s) => format!("parola ({s} · {}): güvenli kasadan yazılacak", alan.anlat()),
                None => format!("parola ({}): güvenli kasadan yazılacak", alan.anlat()),
            },
            Adim::Elle { neden } => match neden {
                Neden::Parola => "parola ya da gizli bilgi: kullanıcı kendi yazacak".into(),
                Neden::Belirsiz => "yazı: nereye yazıldığı kesinleşmedi, kullanıcı kendi yazacak".into(),
                Neden::Tuslar(t) => format!("tuş: {}; nereye gittiği kesinleşmedi, kullanıcı kendi basacak", tuslari_yaz(t)),
                Neden::Diger(s) => format!("{}: kullanıcı kendi yapacak", kisalt(s, 80)),
            },
        }
    }

    pub fn ozet(&self) -> String {
        self.adimlar.iter().enumerate().map(|(i, k)| format!("{}. {}", i + 1, self.anlat(k))).collect::<Vec<_>>().join("\n")
    }

    pub fn parola_kimlikleri(&self) -> Vec<String> {
        self.adimlar
            .iter()
            .filter_map(|k| match &k.adim {
                Adim::Parola { kimlik, .. } => Some(kimlik.clone()),
                _ => None,
            })
            .collect()
    }
}

pub fn ad_denetle(ad: &str) -> Result<String, String> {
    let ad = ad.split_whitespace().collect::<Vec<_>>().join(" ");
    let ad = ad.trim_matches(['"', '\'', '“', '”', '.', ',']).trim();
    if ad.is_empty() || fold(ad).is_empty() {
        return Err("İşe bir ad ver. Örnek: /ogret bitir fatura".into());
    }
    if ad.chars().count() > 60 || ad.starts_with('/') || ad.chars().any(char::is_control) {
        return Err("Bu ad kullanılamaz; en çok 60 harflik düz bir ad ver.".into());
    }
    Ok(ad.into())
}

pub fn ayni_ad(a: &str, b: &str) -> bool {
    fold(a) == fold(b)
}

pub fn hepsi(yol: &Path) -> Result<Vec<Is>, String> {
    json_liste(yol)
}

pub fn bul(yol: &Path, ad: &str) -> Result<Is, String> {
    let ad = ad_denetle(ad)?;
    hepsi(yol)?
        .into_iter()
        .find(|i| ayni_ad(&i.ad, &ad))
        .ok_or_else(|| format!("“{ad}” adlı bir iş öğretilmemiş. Listeyi görmek için: /ogret liste"))
}

/// `degistir` true ise ve eski is degistirildiyse eski isi doner (parola anahtarlarini silmek icin).
pub fn kaydet_degistir(yol: &Path, is: &Is, degistir: bool) -> Result<(bool, Option<Is>), String> {
    let _k = kilitle(yol);
    let mut v = hepsi(yol)?;
    let replaced = match v.iter_mut().find(|i| ayni_ad(&i.ad, &is.ad)) {
        Some(_) if !degistir => return Ok((false, None)),
        Some(eski) => Some(std::mem::replace(eski, is.clone())),
        None => {
            v.push(is.clone());
            None
        }
    };
    yaz(yol, &v)?;
    Ok((true, replaced))
}

/// `false`: bu adda is var ve `degistir` istenmedi; dosyaya dokunulmaz.
#[cfg(test)]
pub fn kaydet(yol: &Path, is: &Is, degistir: bool) -> Result<bool, String> {
    kaydet_degistir(yol, is, degistir).map(|(ok, _)| ok)
}

pub fn sil(yol: &Path, ad: &str) -> Result<Is, String> {
    // Kilitten once okunursa araya giren kaydin parola anahtarlari kasada kalir.
    let _k = kilitle(yol);
    let silinen = bul(yol, ad)?;
    let mut v = hepsi(yol)?;
    v.retain(|i| !ayni_ad(&i.ad, &silinen.ad));
    yaz(yol, &v)?;
    Ok(silinen)
}

fn yaz(yol: &Path, v: &[Is]) -> Result<(), String> {
    let b = serde_json::to_vec_pretty(v).map_err(|e| e.to_string())?;
    atomik_yaz(yol, b).map_err(|e| format!("Öğretilenler kaydedilemedi: {e}"))
}
