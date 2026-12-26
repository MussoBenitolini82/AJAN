//! Parca semasi: JSON'dan okuma, dogrulama, ozet ve beklenen hacim. SolidWorks'e dokunmaz.
//!
//! Birim mm. Plaka merkezi XY'de sifirda, kalinlik +Z yonunde (0..kalinlik). Silindir, boru ve
//! L profil de +Z'ye uzar; milin ekseni X'tir.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::f64::consts::PI;

const EN_KUCUK: f64 = 0.1;
const EN_BUYUK: f64 = 5000.0;
/// Ozellikler arasinda kalmasi gereken en az et (mm).
const PAY: f64 = 0.01;
const EN_COK_OGE: usize = 200;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "tip", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Govde {
    Plaka { en: f64, boy: f64, kalinlik: f64 },
    Silindir { cap: f64, boy: f64 },
    LProfil { yatay: f64, dikey: f64, et: f64, boy: f64 },
    Boru { dis_cap: f64, ic_cap: Option<f64>, et: Option<f64>, boy: f64 },
    Mil { kademeler: Vec<Kademe> },
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Kademe {
    pub(super) cap: f64,
    pub(super) boy: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "tip", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Yer {
    Merkez,
    Kose { kenardan: f64 },
    /// Merkez cevresinde esit aralikli; ilk delik +X yonunde.
    Daire { cap: f64, adet: u32 },
    Noktalar { noktalar: Vec<[f64; 2]> },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub(super) enum Derinlik {
    Mm(f64),
    Yazi(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Delik {
    pub(super) cap: f64,
    /// Sayi ya da "boydan".
    pub(super) derinlik: Derinlik,
    pub(super) yer: Yer,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Cep {
    pub(super) en: f64,
    pub(super) boy: f64,
    pub(super) derinlik: f64,
    #[serde(default)]
    pub(super) x: f64,
    #[serde(default)]
    pub(super) y: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum KenarTip {
    Yuvarlama,
    Pah,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Hangi {
    Ust,
    Tum,
    Uclar,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Kenar {
    pub(super) tip: KenarTip,
    pub(super) olcu: f64,
    pub(super) hangi: Hangi,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Parca {
    pub(super) govde: Govde,
    #[serde(default)]
    pub(super) delikler: Vec<Delik>,
    #[serde(default)]
    pub(super) cepler: Vec<Cep>,
    #[serde(default)]
    pub(super) kose_radyus: Option<f64>,
    #[serde(default)]
    pub(super) kenar: Option<Kenar>,
}

impl Parca {
    pub(super) fn yalin(govde: Govde) -> Self {
        Self { govde, delikler: vec![], cepler: vec![], kose_radyus: None, kenar: None }
    }
}

/// Tarifin parcaya cevrilememesinin iki yolu: eksik/desteklenmeyen (kullaniciya sorulur) ve bozuk JSON.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Sorun {
    Eksik(Vec<String>),
    Desteklenmeyen(Vec<String>),
    Bozuk(String),
}

/// Boyle null kalan alanlar istege baglidir; digerleri eksik olcu sayilir.
const BOS_OLABILIR: &[&str] = &["kose_radyus", "kenar", "ic_cap", "et", "delikler", "cepler", "eksik", "destek_yok"];

fn alan_adi(a: &str) -> &str {
    match a {
        "govde" => "gövde",
        "en" => "en",
        "boy" => "boy",
        "kalinlik" => "kalınlık",
        "cap" => "çap",
        "dis_cap" => "dış çap",
        "yatay" => "yatay kol",
        "dikey" => "dikey kol",
        "kenardan" => "kenardan uzaklık",
        "olcu" => "pah/yuvarlama ölçüsü",
        "hangi" => "hangi kenarlar",
        "x" | "y" | "noktalar" | "yer" => "konum",
        a => a,
    }
}

fn boslari_topla(v: &Value, cikti: &mut Vec<String>) {
    match v {
        Value::Object(m) => {
            let delik = m.contains_key("yer");
            for (k, v) in m {
                // `et` yalniz boruda istege bagli.
                let l_eti = k == "et" && m.get("tip").and_then(Value::as_str) == Some("l_profil");
                if v.is_null() && (l_eti || !BOS_OLABILIR.contains(&k.as_str())) {
                    let ad = alan_adi(k);
                    cikti.push(if delik { format!("delik {ad}") } else { ad.to_string() });
                } else {
                    boslari_topla(v, cikti);
                }
            }
        }
        Value::Array(d) => d.iter().for_each(|v| boslari_topla(v, cikti)),
        _ => {}
    }
}

fn yazi_listesi(v: Option<Value>) -> Vec<String> {
    let Some(Value::Array(d)) = v else { return vec![] };
    d.iter()
        .filter_map(Value::as_str)
        .map(|s| s.trim().chars().take(80).collect::<String>())
        .filter(|s| !s.is_empty())
        .take(10)
        .collect()
}

/// Modelin cevabindaki ilk `{` ile son `}` arasi; sema disi alan ve tur kabul edilmez.
pub(super) fn json_oku(cevap: &str) -> Result<Parca, Sorun> {
    let bozuk = |e: String| Sorun::Bozuk(e);
    let (bas, son) = match (cevap.find('{'), cevap.rfind('}')) {
        (Some(b), Some(s)) if b < s => (b, s),
        _ => return Err(bozuk("JSON yok".into())),
    };
    let mut v: Value = serde_json::from_str(&cevap[bas..=son]).map_err(|e| bozuk(e.to_string()))?;
    let Some(m) = v.as_object_mut() else { return Err(bozuk("nesne değil".into())) };
    let mut eksik = yazi_listesi(m.remove("eksik"));
    let disi = yazi_listesi(m.remove("destek_yok"));
    m.retain(|k, v| !(v.is_null() && BOS_OLABILIR.contains(&k.as_str())));
    if !disi.is_empty() {
        return Err(Sorun::Desteklenmeyen(disi));
    }
    if eksik.is_empty() {
        boslari_topla(&v, &mut eksik);
    }
    if !eksik.is_empty() {
        eksik.dedup();
        return Err(Sorun::Eksik(eksik));
    }
    let p: Parca = serde_json::from_value(v).map_err(|e| bozuk(e.to_string()))?;
    if let Govde::Boru { ic_cap: None, et: None, .. } = p.govde {
        return Err(Sorun::Eksik(vec!["iç çap ya da et kalınlığı".into()]));
    }
    Ok(p)
}

impl Govde {
    /// Boruda ic cap dogrudan ya da et kalinligindan.
    pub(super) fn boru_ic(dis: f64, ic: Option<f64>, et: Option<f64>) -> f64 {
        ic.unwrap_or_else(|| dis - 2.0 * et.unwrap_or(0.0))
    }

    /// Cekme yonundeki boy (mil haric).
    pub(super) fn yukseklik(&self) -> f64 {
        match self {
            Govde::Plaka { kalinlik, .. } => *kalinlik,
            Govde::Silindir { boy, .. } | Govde::LProfil { boy, .. } | Govde::Boru { boy, .. } => *boy,
            Govde::Mil { kademeler } => kademeler.iter().map(|k| k.boy).sum(),
        }
    }
}

impl Delik {
    /// None: boydan.
    pub(super) fn kor(&self) -> Option<f64> {
        match self.derinlik {
            Derinlik::Mm(d) => Some(d),
            Derinlik::Yazi(_) => None,
        }
    }

    pub(super) fn merkezler(&self, govde: &Govde) -> Vec<[f64; 2]> {
        match &self.yer {
            Yer::Merkez => vec![[0.0, 0.0]],
            Yer::Kose { kenardan: k } => {
                let Govde::Plaka { en, boy, .. } = govde else { return vec![] };
                let (x, y) = (en / 2.0 - k, boy / 2.0 - k);
                vec![[-x, -y], [x, -y], [x, y], [-x, y]]
            }
            Yer::Daire { cap, adet } => (0..*adet)
                .map(|i| {
                    let a = 2.0 * PI * f64::from(i) / f64::from(*adet);
                    [cap / 2.0 * a.cos(), cap / 2.0 * a.sin()]
                })
                .collect(),
            Yer::Noktalar { noktalar } => noktalar.clone(),
        }
    }
}

/// Adiyla butun uzunluk olculeri (konumlar haric).
pub(super) fn olculer(p: &Parca) -> Vec<(&'static str, f64)> {
    let mut o = match &p.govde {
        Govde::Plaka { en, boy, kalinlik } => vec![("en", *en), ("boy", *boy), ("kalınlık", *kalinlik)],
        Govde::Silindir { cap, boy } => vec![("çap", *cap), ("boy", *boy)],
        Govde::LProfil { yatay, dikey, et, boy } => {
            vec![("yatay kol", *yatay), ("dikey kol", *dikey), ("et kalınlığı", *et), ("boy", *boy)]
        }
        Govde::Boru { dis_cap, ic_cap, et, boy } => {
            let mut o = vec![("dış çap", *dis_cap), ("boy", *boy)];
            o.extend(ic_cap.map(|c| ("iç çap", c)));
            o.extend(et.map(|e| ("et kalınlığı", e)));
            o
        }
        Govde::Mil { kademeler } => {
            kademeler.iter().flat_map(|k| [("kademe çapı", k.cap), ("kademe boyu", k.boy)]).collect()
        }
    };
    for d in &p.delikler {
        o.push(("delik çapı", d.cap));
        o.extend(d.kor().map(|d| ("delik derinliği", d)));
        match d.yer {
            Yer::Kose { kenardan } => o.push(("delik kenar uzaklığı", kenardan)),
            Yer::Daire { cap, .. } => o.push(("delik dairesi çapı", cap)),
            _ => {}
        }
    }
    for c in &p.cepler {
        o.extend([("cep eni", c.en), ("cep boyu", c.boy), ("cep derinliği", c.derinlik)]);
    }
    o.extend(p.kose_radyus.map(|r| ("köşe radyüsü", r)));
    o.extend(p.kenar.map(|k| ("pah/yuvarlama ölçüsü", k.olcu)));
    o
}

/// Koseleri `r` yaricapli dikdortgene isaretli uzaklik; icerisi eksi.
fn dikdortgene_uzaklik([x, y]: [f64; 2], en: f64, boy: f64, r: f64) -> f64 {
    let (qx, qy) = (x.abs() - (en / 2.0 - r), y.abs() - (boy / 2.0 - r));
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
}

/// Noktanin govde kesitinin disina isaretli uzakligi; icerisi eksi. L profil ve milde yuzey islemi yok.
fn kesite_uzaklik(p: &Parca, n: [f64; 2]) -> f64 {
    match p.govde {
        Govde::Plaka { en, boy, .. } => dikdortgene_uzaklik(n, en, boy, p.kose_radyus.unwrap_or(0.0)),
        Govde::Silindir { cap, .. } => n[0].hypot(n[1]) - cap / 2.0,
        Govde::Boru { dis_cap, ic_cap, et, .. } => {
            let m = n[0].hypot(n[1]);
            (m - dis_cap / 2.0).max(Govde::boru_ic(dis_cap, ic_cap, et) / 2.0 - m)
        }
        _ => f64::INFINITY,
    }
}

/// Noktanin cebin dikdortgenine isaretli uzakligi.
fn cebe_uzaklik(c: &Cep, n: [f64; 2]) -> f64 {
    dikdortgene_uzaklik([n[0] - c.x, n[1] - c.y], c.en, c.boy, 0.0)
}

/// Delik butunuyle cebin icinde mi (boydan delik cep tabanindan baslar).
fn cep_icinde(c: &Cep, n: [f64; 2], yaricap: f64) -> bool {
    cebe_uzaklik(c, n) + yaricap < -PAY
}

pub(super) fn dogrula(p: &Parca) -> Result<(), String> {
    for (ad, d) in olculer(p) {
        if !(EN_KUCUK..=EN_BUYUK).contains(&d) {
            return Err(format!("{ad} {} mm olamaz; 0,1 ile 5000 mm arasında olmalı.", s(d)));
        }
    }
    let duz_yuzlu = matches!(p.govde, Govde::Plaka { .. } | Govde::Silindir { .. } | Govde::Boru { .. });
    if !duz_yuzlu && !(p.delikler.is_empty() && p.cepler.is_empty()) {
        return Err("L profil ve milde delik ya da cep henüz çizilemiyor.".into());
    }
    match &p.govde {
        Govde::LProfil { yatay, dikey, et, .. } if et + PAY >= yatay.min(*dikey) => {
            return Err("L profilin et kalınlığı kollarından küçük olmalı.".into());
        }
        Govde::Boru { dis_cap, ic_cap, et, .. } => {
            let ic = Govde::boru_ic(*dis_cap, *ic_cap, *et);
            if ic < EN_KUCUK || ic + 2.0 * PAY >= *dis_cap {
                return Err("Borunun iç çapı sıfırdan büyük, dış çaptan küçük olmalı.".into());
            }
            if ic_cap.zip(*et).is_some_and(|(i, e)| (dis_cap - 2.0 * e - i).abs() > 1e-6) {
                return Err("Borunun iç çapı ile et kalınlığı birbirini tutmuyor.".into());
            }
        }
        Govde::Mil { kademeler } => {
            if kademeler.is_empty() || kademeler.len() > 30 {
                return Err("Milde 1 ile 30 arasında kademe olmalı.".into());
            }
            if kademeler.windows(2).any(|k| (k[0].cap - k[1].cap).abs() < PAY) {
                return Err("Milde art arda iki kademenin çapı aynı; tek kademe olarak yaz.".into());
            }
            if p.govde.yukseklik() > EN_BUYUK {
                return Err("Milin toplam boyu 5000 mm'yi geçiyor.".into());
            }
        }
        _ => {}
    }
    let kalin = p.govde.yukseklik();
    if let Some(r) = p.kose_radyus {
        let Govde::Plaka { en, boy, .. } = p.govde else {
            return Err("Köşe radyüsü yalnız plakada çizilebiliyor.".into());
        };
        if 2.0 * r + PAY >= en.min(boy) {
            return Err(format!("R{} köşe radyüsü {}×{} plakaya sığmıyor.", s(r), s(en), s(boy)));
        }
    }
    let pay = PAY + kenar_dogrula(p)?;

    if p.cepler.len() > 20 {
        return Err("En çok 20 cep çizilebilir.".into());
    }
    if matches!(p.govde, Govde::Boru { .. }) && !p.cepler.is_empty() {
        return Err("Boruda cep henüz çizilemiyor.".into());
    }
    for (i, c) in p.cepler.iter().enumerate() {
        if c.derinlik + PAY >= kalin {
            return Err(format!("Cep derinliği {} mm, gövde kalınlığından ({} mm) küçük olmalı.", s(c.derinlik), s(kalin)));
        }
        // Kanal kenara kadar gidebilir; pah/yuvarlama varsa gidemez.
        let sinir = if p.kenar.is_some() { -pay } else { 1e-6 };
        let (a, b) = (c.en / 2.0, c.boy / 2.0);
        if [[-a, -b], [a, -b], [a, b], [-a, b]].iter().any(|k| kesite_uzaklik(p, [c.x + k[0], c.y + k[1]]) > sinir) {
            return Err(format!("{}×{} cep gövdenin dışına taşıyor.", s(c.en), s(c.boy)));
        }
        if matches!(p.govde, Govde::Plaka { en, boy, .. } if c.en + PAY >= en && c.boy + PAY >= boy) {
            return Err("Cep plakanın bütün üst yüzünü kaplıyor.".into());
        }
        if p.cepler[..i].iter().any(|o| {
            (o.x - c.x).abs() < (o.en + c.en) / 2.0 + PAY && (o.y - c.y).abs() < (o.boy + c.boy) / 2.0 + PAY
        }) {
            return Err("Cepler birbiriyle çakışıyor.".into());
        }
    }

    let mut onceki: Vec<([f64; 2], f64)> = vec![];
    for d in &p.delikler {
        if matches!(&d.derinlik, Derinlik::Yazi(y) if y != "boydan") {
            return Err("Delik derinliği sayı ya da \"boydan\" olmalı.".into());
        }
        if d.kor().is_some_and(|k| k + PAY >= kalin) {
            return Err(format!("Kör delik derinliği gövde kalınlığından ({} mm) küçük olmalı.", s(kalin)));
        }
        match &d.yer {
            Yer::Kose { .. } if !matches!(p.govde, Govde::Plaka { .. }) => {
                return Err("Köşe delikleri yalnız plakada olur.".into());
            }
            Yer::Daire { adet, .. } if !(2..=EN_COK_OGE as u32).contains(adet) => {
                return Err("Dairesel dizide 2 ile 200 arasında delik olmalı.".into());
            }
            Yer::Noktalar { noktalar } if noktalar.is_empty() => {
                return Err("Delik konumu verilmemiş.".into());
            }
            _ => {}
        }
        let r = d.cap / 2.0;
        for m in d.merkezler(&p.govde) {
            if matches!(d.yer, Yer::Kose { kenardan } if kenardan < r + pay) || kesite_uzaklik(p, m) + r + pay > 0.0 {
                return Err(format!("Ø{} delik ({}; {}) gövdenin içine sığmıyor.", s(d.cap), s(m[0]), s(m[1])));
            }
            if onceki.iter().any(|(o, or)| (o[0] - m[0]).hypot(o[1] - m[1]) < r + or + PAY) {
                return Err(format!("Ø{} delikler birbiriyle çakışıyor.", s(d.cap)));
            }
            for c in &p.cepler {
                let boydan_ic = d.kor().is_none() && cep_icinde(c, m, r);
                if !boydan_ic && cebe_uzaklik(c, m) < r + PAY {
                    return Err(format!("Ø{} delik cep ile çakışıyor.", s(d.cap)));
                }
            }
            onceki.push((m, r));
            if onceki.len() > EN_COK_OGE {
                return Err("En çok 200 delik çizilebilir.".into());
            }
        }
    }
    Ok(())
}

/// Pah/yuvarlama siginca kenardan iceri yedigi pay (mm), yoksa 0.
fn kenar_dogrula(p: &Parca) -> Result<f64, String> {
    let Some(k) = p.kenar else { return Ok(0.0) };
    let ad = if k.tip == KenarTip::Pah { "pah" } else { "yuvarlama" };
    let sigmaz = || Err(format!("{} mm {ad} bu parçaya sığmıyor.", s(k.olcu)));
    let (uc, kalin) = (k.hangi != Hangi::Ust, p.govde.yukseklik());
    if (if uc { 2.0 } else { 1.0 }) * k.olcu + PAY >= kalin {
        return sigmaz();
    }
    let dar = match &p.govde {
        Govde::Plaka { en, boy, .. } => {
            if k.hangi == Hangi::Uclar {
                return Err("Plakada pah/yuvarlama üst ya da tüm kenarlara verilir.".into());
            }
            if p.kose_radyus.is_some_and(|r| k.olcu > r || (k.tip == KenarTip::Pah && k.olcu >= r)) {
                return Err(format!("{} mm {ad} köşe radyüsünden büyük olamaz.", s(k.olcu)));
            }
            en.min(*boy)
        }
        Govde::Silindir { cap, .. } => *cap,
        Govde::Boru { dis_cap, ic_cap, et, .. } => (dis_cap - Govde::boru_ic(*dis_cap, *ic_cap, *et)) / 2.0,
        Govde::Mil { kademeler } => {
            if k.hangi != Hangi::Uclar {
                return Err("Milde pah/yuvarlama yalnız iki uca verilebiliyor.".into());
            }
            let uclar = [kademeler[0], kademeler[kademeler.len() - 1]];
            if uclar.iter().any(|u| k.olcu + PAY >= u.boy) {
                return sigmaz();
            }
            uclar[0].cap.min(uclar[1].cap)
        }
        Govde::LProfil { .. } => return Err("L profilde pah/yuvarlama henüz çizilemiyor.".into()),
    };
    if 2.0 * k.olcu + PAY >= dar {
        return sigmaz();
    }
    Ok(k.olcu)
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Beklenen {
    /// mm3
    pub(super) hacim: f64,
    pub(super) alt: [f64; 3],
    pub(super) ust: [f64; 3],
    /// Agirlik merkezinin XY'si; hacim ve kutunun yakalayamadigi konum hatasi icin.
    pub(super) merkez: Option<[f64; 2]>,
}

/// Bir kesit cevresi boyunca pah/yuvarlamanin goturdugu hacim.
/// `d` mm iceri kayan kesitin alan farki `p*d - k*d^2`; bunun yukseklik boyunca integrali.
fn cevre_kaybi(p: f64, k: f64, o: f64, tip: KenarTip) -> f64 {
    match tip {
        KenarTip::Pah => p * o * o / 2.0 - k * o.powi(3) / 3.0,
        KenarTip::Yuvarlama => p * o * o * (1.0 - PI / 4.0) - k * o.powi(3) * (5.0 / 3.0 - PI / 2.0),
    }
}

/// Kose radyussuz blokta 12 kenarin hepsi.
fn blok_kaybi(b: [f64; 3], o: f64, tip: KenarTip) -> f64 {
    match tip {
        KenarTip::Yuvarlama => {
            let [x, y, z] = b.map(|k| k - 2.0 * o);
            let kalan = x * y * z
                + 2.0 * o * (x * y + y * z + x * z)
                + PI * o * o * (x + y + z)
                + 4.0 / 3.0 * PI * o.powi(3);
            b.iter().product::<f64>() - kalan
        }
        // Uc pahin kosede birlesimi: her kosede 3c^3/4 iki kez sayilir, SolidWorks ucgen yuz de keser (c^3/12).
        KenarTip::Pah => 2.0 * o * o * b.iter().sum::<f64>() - 8.0 * o.powi(3) * (0.75 - 1.0 / 12.0),
    }
}

pub(super) fn beklenen(p: &Parca) -> Beklenen {
    let kalin = p.govde.yukseklik();
    let daire = |c: f64| PI * c * c / 4.0;
    let (mut hacim, alt, ust, mut merkez) = match &p.govde {
        Govde::Plaka { en, boy, .. } => {
            let r = p.kose_radyus.unwrap_or(0.0);
            let (x, y) = (en / 2.0, boy / 2.0);
            ((en * boy - (4.0 - PI) * r * r) * kalin, [-x, -y, 0.0], [x, y, kalin], Some([0.0, 0.0]))
        }
        Govde::Silindir { cap, .. } => {
            let r = cap / 2.0;
            (daire(*cap) * kalin, [-r, -r, 0.0], [r, r, kalin], Some([0.0, 0.0]))
        }
        Govde::Boru { dis_cap, ic_cap, et, .. } => {
            let (r, ic) = (dis_cap / 2.0, Govde::boru_ic(*dis_cap, *ic_cap, *et));
            ((daire(*dis_cap) - daire(ic)) * kalin, [-r, -r, 0.0], [r, r, kalin], Some([0.0, 0.0]))
        }
        Govde::LProfil { yatay: a, dikey: b, et, .. } => {
            let (a1, a2) = (a * et, (b - et) * et);
            let m = [(a1 * a / 2.0 + a2 * et / 2.0) / (a1 + a2), (a1 * et / 2.0 + a2 * (b + et) / 2.0) / (a1 + a2)];
            ((a1 + a2) * kalin, [0.0; 3], [*a, *b, kalin], Some(m))
        }
        Govde::Mil { kademeler } => {
            let r = kademeler.iter().map(|k| k.cap).fold(0.0, f64::max) / 2.0;
            let (mut v, mut mx, mut x) = (0.0, 0.0, 0.0);
            for k in kademeler {
                let h = daire(k.cap) * k.boy;
                v += h;
                mx += h * (x + k.boy / 2.0);
                x += k.boy;
            }
            let m = p.kenar.is_none().then_some([mx / v, 0.0]);
            (v, [0.0, -r, -r], [kalin, r, r], m)
        }
    };
    if let Some(k) = p.kenar {
        let kayip = |p: f64, i: f64| cevre_kaybi(p, i, k.olcu, k.tip);
        let uc = if k.hangi == Hangi::Ust { 1.0 } else { 2.0 };
        hacim -= match &p.govde {
            Govde::Plaka { en, boy, kalinlik } => match (p.kose_radyus, k.hangi) {
                (None, Hangi::Tum) => blok_kaybi([*en, *boy, *kalinlik], k.olcu, k.tip),
                (None, _) => kayip(2.0 * (en + boy), 4.0),
                (Some(r), _) => uc * kayip(2.0 * (en + boy) - 2.0 * (4.0 - PI) * r, PI),
            },
            Govde::Silindir { cap, .. } => uc * kayip(PI * cap, PI),
            Govde::Boru { dis_cap, ic_cap, et, .. } => {
                uc * (kayip(PI * dis_cap, PI) + kayip(PI * Govde::boru_ic(*dis_cap, *ic_cap, *et), -PI))
            }
            Govde::Mil { kademeler } => {
                kayip(PI * kademeler[0].cap, PI) + kayip(PI * kademeler[kademeler.len() - 1].cap, PI)
            }
            Govde::LProfil { .. } => 0.0,
        };
    }
    // Delik ve cepler: hacim ve XY momenti birlikte duser.
    let mut moment = [0.0, 0.0];
    let mut dus = |v: f64, m: [f64; 2]| {
        hacim -= v;
        moment[0] -= v * m[0];
        moment[1] -= v * m[1];
    };
    for c in &p.cepler {
        dus(c.en * c.boy * c.derinlik, [c.x, c.y]);
    }
    for d in &p.delikler {
        for m in d.merkezler(&p.govde) {
            let cepte = p.cepler.iter().find(|c| cep_icinde(c, m, d.cap / 2.0)).map_or(0.0, |c| c.derinlik);
            dus(daire(d.cap) * d.kor().unwrap_or(kalin - cepte), m);
        }
    }
    if !(p.cepler.is_empty() && p.delikler.is_empty()) {
        merkez = Some([moment[0] / hacim, moment[1] / hacim]);
    }
    Beklenen { hacim, alt, ust, merkez }
}

/// Turkce sayi: en cok uc ondalik, sondaki sifirlar atilir.
pub(super) fn s(d: f64) -> String {
    let m = format!("{d:.3}");
    let m = m.trim_end_matches('0').trim_end_matches('.');
    if m == "-0" { "0".into() } else { m.replace('.', ",") }
}

/// Onayda ve sonuc iletisinde gosterilen duz ozet.
pub(super) fn ozet(p: &Parca) -> String {
    let mut o = vec![match &p.govde {
        Govde::Plaka { en, boy, kalinlik } => format!("{}×{}×{} mm plaka", s(*en), s(*boy), s(*kalinlik)),
        Govde::Silindir { cap, boy } => format!("Ø{}×{} mm silindir", s(*cap), s(*boy)),
        Govde::LProfil { yatay, dikey, et, boy } => {
            format!("{}×{}×{} mm L profil, boy {} mm", s(*yatay), s(*dikey), s(*et), s(*boy))
        }
        Govde::Boru { dis_cap, ic_cap, et, boy } => {
            let ic = Govde::boru_ic(*dis_cap, *ic_cap, *et);
            format!("dış Ø{}, iç Ø{}, boy {} mm boru", s(*dis_cap), s(ic), s(*boy))
        }
        Govde::Mil { kademeler } => {
            let k: Vec<_> = kademeler.iter().map(|k| format!("Ø{}×{}", s(k.cap), s(k.boy))).collect();
            format!("kademeli mil: {} mm", k.join(" + "))
        }
    }];
    for d in &p.delikler {
        let adet = d.merkezler(&p.govde).len();
        let der = d.kor().map_or("boydan".into(), |k| format!("{} mm derin", s(k)));
        let yer = match &d.yer {
            Yer::Merkez => "merkezde".into(),
            Yer::Kose { kenardan } => format!("köşelerde, kenarlardan {} mm", s(*kenardan)),
            Yer::Daire { cap, .. } => format!("Ø{} daire üzerinde eşit aralıklı", s(*cap)),
            Yer::Noktalar { noktalar } => {
                let n: Vec<_> = noktalar.iter().map(|n| format!("({}; {})", s(n[0]), s(n[1]))).collect();
                format!("merkeze göre {}", n.join(" "))
            }
        };
        o.push(format!("{adet} delik Ø{} {der}, {yer}", s(d.cap)));
    }
    for c in &p.cepler {
        let yer = if c.x == 0.0 && c.y == 0.0 {
            "ortada".into()
        } else {
            format!("merkeze göre ({}; {})", s(c.x), s(c.y))
        };
        o.push(format!("{}×{} mm cep, {} mm derin, {yer}", s(c.en), s(c.boy), s(c.derinlik)));
    }
    o.extend(p.kose_radyus.map(|r| format!("köşeler R{}", s(r))));
    if let Some(k) = p.kenar {
        let boru = matches!(p.govde, Govde::Boru { .. });
        let nere = match k.hangi {
            Hangi::Ust if boru => "üst ucun iç ve dış kenarı",
            _ if boru => "iki ucun iç ve dış kenarları",
            Hangi::Ust => "üst kenarlar",
            Hangi::Tum => "tüm dış kenarlar",
            Hangi::Uclar => "iki uç",
        };
        o.push(match k.tip {
            KenarTip::Pah => format!("{nere} {}×45° pah", s(k.olcu)),
            KenarTip::Yuvarlama => format!("{nere} R{} yuvarlama", s(k.olcu)),
        });
    }
    o.join("; ")
}
