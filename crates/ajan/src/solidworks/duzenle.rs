//! Son cizime konusma diliyle duzenleme, geri alma ve kaydetme cumleleri. SolidWorks'e ve modele gitmez.

use super::parca::{Cep, Delik, Derinlik, Govde, Hangi, Kenar, KenarTip, Parca, Yer};
use super::tarif::{adet_belirsiz, adet_yazili_mi, imle, Im};
use guvenlik::fold;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Tur {
    Stl,
    Step,
    Parca,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Niyet {
    /// `acik`: cizim adiyla soylendi; tek basina "geri al" baska isi de anlatabilir.
    Geri { acik: bool },
    Kaydet(Tur),
}

pub(super) fn niyet(metin: &str) -> Option<Niyet> {
    let f = fold(metin);
    let k: Vec<&str> = f
        .split(' ')
        .map(|k| k.trim_matches(['.', ',', '!', '?', '"']))
        .filter(|k| !matches!(*k, "" | "lutfen" | "ajan" | "hadi" | "simdi" | "tamam" | "misin" | "bana"))
        .collect();
    if let [bas @ .., "geri", "al" | "alir"] = &k[..] {
        return match bas {
            [] | ["bunu"] | ["son", "degisikligi"] => Some(Niyet::Geri { acik: false }),
            ["cizimi" | "parcayi"] | ["son", "cizimi"] | ["cizimdeki" | "parcadaki", "son", "degisikligi"] => {
                Some(Niyet::Geri { acik: true })
            }
            _ => None,
        };
    }
    let [bas @ .., "kaydet" | "kaydeder"] = &k[..] else { return None };
    let (mut tur, mut parca) = (None, false);
    for k in bas {
        let t = match *k {
            "stl" => Tur::Stl,
            "step" | "stp" => Tur::Step,
            "parcayi" | "modeli" | "cizimi" => {
                parca = true;
                continue;
            }
            "olarak" | "dosyasi" | "formatinda" | "bunu" | "son" => continue,
            _ => return None,
        };
        if tur.replace(t).is_some() {
            return None;
        }
    }
    tur.or(parca.then_some(Tur::Parca)).map(Niyet::Kaydet)
}

/// Taninan sozcugun anlami; "" bir sey degistirmez. Tekil "kose" ve "kenar" bilerek yok: hangisi oldugu belirsiz.
fn etiket(k: &str) -> Option<&'static str> {
    Some(match k {
        "x" => "x",
        "orta" | "ortaya" | "ortada" | "ortasina" | "ortasinda" | "ortasini" | "ortasindan" | "merkeze" | "merkezine" | "merkezde" => "orta",
        "koseler" | "koselere" | "koselerde" | "koselerine" | "koselerinde" | "koseleri" | "koselerini" => "kose",
        "kenarlar" | "kenarlara" | "kenarlari" | "kenarlarini" | "kenarlarina" => "kenar",
        "uclara" | "uclarina" | "uclari" | "uclarini" => "uc",
        "ust" => "ust",
        "tum" | "butun" => "tum",
        "delik" | "del" | "deler" => "delik",
        "deligi" | "deligin" => "deligi",
        "delikleri" | "deliklerin" | "deliklerini" => "delikler",
        "cep" => "cep",
        "cebi" | "cepleri" => "cepler",
        "pah" => "pah",
        "pahi" | "pahlari" => "pahlar",
        "yuvarla" | "yuvarlat" | "yuvarlar" | "yuvarlama" | "radyus" | "r" => "yuvarla",
        "yuvarlamayi" | "yuvarlamalari" => "yuvarlamalar",
        "boydan" | "boya" => "boydan",
        "kaldir" | "kaldirir" | "sil" | "siler" => "kaldir",
        // "delikleri çıkar" ile "kalınlığı 15'e çıkar" ayri islerdir.
        "cikar" | "cikart" | "cikarir" => "cikar",
        "dusur" | "indir" | "getir" => "getir",
        "cap" | "capinda" | "capli" => "cap",
        "capi" | "capini" => "capi",
        "kalinlik" | "kalinligi" | "kalinligini" => "kalinlik",
        "yukseklik" | "yuksekligi" | "yuksekligini" => "yukseklik",
        "boy" | "boyu" | "boyunu" => "boy",
        "uzunluk" | "uzunlugu" | "uzunlugunu" => "uzunluk",
        "en" | "eni" | "enini" | "genislik" | "genisligi" | "genisligini" => "en",
        "et" => "et",
        "dis" => "dis",
        "ic" => "ic",
        "ac" | "acar" | "acsana" | "ekle" | "ekler" | "koy" | "koyar" | "yap" | "yapar" | "yapsana" | "ver" | "verir" | "at" | "atar"
        | "ayarla" | "degistir" | "ajan" | "hadi" | "simdi" | "tamam" | "de" | "da" | "sonra" | "parcanin" | "parcaya" | "plakanin"
        | "plakaya" | "silindirin" | "silindire" | "kutunun" | "kutuya" | "borunun" | "cizimin" | "cizime" | "bunun" | "buna" | "onun"
        | "ona" | "iceride" | "iceriden" | "icerde" | "uzaklikta" | "uzakta" => "",
        _ => return None,
    })
}

#[derive(Default)]
struct Cumle {
    var: Vec<&'static str>,
    sayi: Vec<f64>,
    kenardan: Option<f64>,
    derin: Option<f64>,
}

impl Cumle {
    /// Tek yabanci sozcuk bile None.
    fn oku(metin: &str) -> Option<Self> {
        let imler = imle(&metin.replace(['?', '!'], " "))?;
        let mut c = Self::default();
        let mut i = 0;
        while i < imler.len() {
            let sonraki = match imler.get(i + 1) {
                Some(Im::Sayi(d)) => Some(*d),
                _ => None,
            };
            match &imler[i] {
                Im::Sayi(d) => c.sayi.push(*d),
                Im::Virgul => {}
                Im::Kelime(k) => {
                    let (hedef, one) = match k.as_str() {
                        "kenardan" | "kenarlardan" => (&mut c.kenardan, true),
                        "derinligi" | "derinlik" => (&mut c.derin, true),
                        "derin" | "derinliginde" | "derinlikte" | "derinlikli" => (&mut c.derin, false),
                        k => {
                            let e = etiket(k)?;
                            if !e.is_empty() && !c.var.contains(&e) {
                                c.var.push(e);
                            }
                            i += 1;
                            continue;
                        }
                    };
                    // "derinliği 5" ama "5 derinliğinde".
                    let d = match sonraki.filter(|_| one) {
                        Some(d) => {
                            i += 1;
                            d
                        }
                        None => c.sayi.pop()?,
                    };
                    if hedef.replace(d).is_some() {
                        return None;
                    }
                }
            }
            i += 1;
        }
        Some(c)
    }

    fn var(&self, e: &str) -> bool {
        self.var.contains(&e)
    }

    /// `gerek`in hepsi var, `olabilir` disinda baska sey yok.
    fn yalniz(&self, gerek: &[&str], olabilir: &[&str]) -> bool {
        gerek.iter().all(|g| self.var(g)) && self.var.iter().all(|v| gerek.contains(v) || olabilir.contains(v))
    }
}

type Sonuc = Option<Result<Parca, String>>;

fn hata(m: &str) -> Sonuc {
    Some(Err(m.into()))
}

/// Cumle acikca son parcanin duzenlemesiyse yeni parca ya da kullaniciya soylenecek eksik; degilse None.
pub(super) fn uygula(metin: &str, eski: &Parca) -> Sonuc {
    let c = Cumle::oku(metin)?;
    let ek = c.kenardan.is_some() || c.derin.is_some();
    let r = if c.var("kaldir") || (c.var("cikar") && !c.var("x")) {
        if ek || !c.sayi.is_empty() {
            return None;
        }
        kaldir(&c, eski)
    } else if c.yalniz(&["delik"], &["orta", "kose", "cap", "boydan"]) {
        delik_ac(&c, metin, eski)
    } else if c.yalniz(&["cep"], &["orta", "x"]) && c.kenardan.is_none() {
        cep_ac(&c, eski)
    } else if ek {
        return None;
    } else {
        kenarlar(&c, eski).or_else(|| olcu_degistir(&c, eski))
    }?;
    Some(r.and_then(|p| if p == *eski { Err("Parça zaten öyle.".into()) } else { Ok(p) }))
}

fn kaldir(c: &Cumle, eski: &Parca) -> Sonuc {
    let mut p = eski.clone();
    let ne = |e: &str| c.yalniz(&[e], &["kaldir", "cikar"]);
    if ne("delikler") || ne("deligi") {
        if p.delikler.is_empty() {
            return hata("Parçada delik yok.");
        }
        if ne("deligi") && delik_sayisi(&p) > 1 {
            return hata("Birden çok delik var; hepsi için \"delikleri kaldır\" de.");
        }
        p.delikler.clear();
    } else if ne("cepler") {
        if p.cepler.is_empty() {
            return hata("Parçada cep yok.");
        }
        p.cepler.clear();
    } else if ne("pahlar") {
        if p.kenar.is_none_or(|k| k.tip != KenarTip::Pah) {
            return hata("Parçada pah yok.");
        }
        p.kenar = None;
    } else if ne("yuvarlamalar") {
        let kenar = p.kenar.is_some_and(|k| k.tip == KenarTip::Yuvarlama);
        if !kenar && p.kose_radyus.is_none() {
            return hata("Parçada yuvarlama yok.");
        }
        p.kose_radyus = None;
        p.kenar = p.kenar.filter(|_| !kenar);
    } else {
        return None;
    }
    Some(Ok(p))
}

fn delik_sayisi(p: &Parca) -> usize {
    p.delikler.iter().map(|d| d.merkezler(&p.govde).len()).sum()
}

fn delik_ac(c: &Cumle, metin: &str, eski: &Parca) -> Sonuc {
    let (orta, kose) = (c.var("orta"), c.var("kose"));
    if adet_belirsiz(metin) || orta && (kose || c.kenardan.is_some()) || c.var("boydan") && c.derin.is_some() {
        return None;
    }
    let cap = match (kose, &c.sayi[..]) {
        // "4 delik", "1 delik": sayi adettir.
        (true, [4.0]) | (false, [1.0]) if adet_yazili_mi(metin) => None,
        (true, [d] | [4.0, d]) | (false, [d] | [1.0, d]) => Some(*d),
        (_, []) => None,
        _ => return None,
    };
    let Some(cap) = cap else { return hata("Delik kaç mm olsun? Ör. \"ortasına 8 mm delik aç\".") };
    let yer = match (orta, kose, c.kenardan) {
        (true, ..) => Yer::Merkez,
        (_, true, Some(kenardan)) => Yer::Kose { kenardan },
        (_, true, None) => return hata("Köşe delikleri kenardan kaç mm içeride olsun? Ör. \"köşelere 6 mm delik, kenardan 10\"."),
        _ => return hata("Delik nereye açılsın? Ör. \"ortasına 8 mm delik aç\" ya da \"köşelere 6 mm delik, kenardan 10\"."),
    };
    let derinlik = c.derin.map_or_else(|| Derinlik::Yazi("boydan".into()), Derinlik::Mm);
    let mut p = eski.clone();
    p.delikler.push(Delik { cap, derinlik, yer });
    Some(Ok(p))
}

fn cep_ac(c: &Cumle, eski: &Parca) -> Sonuc {
    let [en, boy] = c.sayi[..] else {
        return if c.sayi.is_empty() { hata("Cebin ölçüsü ne olsun? Ör. \"ortasına 40x20 5 derinliğinde cep aç\".") } else { None };
    };
    let Some(derinlik) = c.derin else {
        return hata("Cep kaç mm derin olsun? Ör. \"ortasına 40x20 5 derinliğinde cep aç\".");
    };
    let mut p = eski.clone();
    p.cepler.push(Cep { en, boy, derinlik, x: 0.0, y: 0.0 });
    Some(Ok(p))
}

/// Kenar ve kose yuvarlama, pah.
fn kenarlar(c: &Cumle, eski: &Parca) -> Sonuc {
    let tip = match (c.var("pah"), c.var("yuvarla")) {
        (true, false) => KenarTip::Pah,
        (false, true) => KenarTip::Yuvarlama,
        _ => return None,
    };
    let is = if tip == KenarTip::Pah { "pah" } else { "yuvarla" };
    let kose = c.yalniz(&["kose", "yuvarla"], &["tum"]);
    let uc = c.yalniz(&["uc", is], &["tum"]);
    let ust = c.yalniz(&["kenar", "ust", is], &[]);
    if !(kose || uc || ust || c.yalniz(&["kenar", is], &["tum"])) {
        return None;
    }
    let olcu = match c.sayi[..] {
        [o] => o,
        [] => return hata("Kaç mm olsun? Ör. \"kenarlarını 2 yuvarla\"."),
        _ => return None,
    };
    let mut p = eski.clone();
    if kose {
        p.kose_radyus = Some(olcu);
        return Some(Ok(p));
    }
    if p.kenar.is_some_and(|k| k.tip != tip) {
        return hata("Pah ile kenar yuvarlama aynı parçada birlikte çizilemiyor; önce \"pahı kaldır\" ya da \"yuvarlamayı kaldır\" de.");
    }
    let hangi = match p.govde {
        _ if ust => Hangi::Ust,
        Govde::Plaka { .. } if !uc => Hangi::Tum,
        _ => Hangi::Uclar,
    };
    p.kenar = Some(Kenar { tip, olcu, hangi });
    Some(Ok(p))
}

fn olcu_degistir(c: &Cumle, eski: &Parca) -> Sonuc {
    let [yeni] = c.sayi[..] else { return None };
    // "boyunu 10 düşür" fark, "boyunu 10'a düşür" yeni olcudur.
    if (c.var("cikar") || c.var("getir")) && !c.var("x") {
        return None;
    }
    let ne = |e: &[&str]| c.yalniz(e, &["x", "cikar", "getir"]);
    let mut p = eski.clone();
    let tek = ne(&["deligi"]) || ne(&["deligi", "capi"]);
    if tek || ne(&["delikler"]) || ne(&["delikler", "capi"]) || ne(&["delik", "capi"]) {
        if p.delikler.is_empty() {
            return hata("Parçada delik yok.");
        }
        if tek && delik_sayisi(&p) > 1 {
            return hata("Birden çok delik var; hepsi için \"delikleri 10 yap\" de.");
        }
        p.delikler.iter_mut().for_each(|d| d.cap = yeni);
        return Some(Ok(p));
    }
    let cap = ne(&["cap"]) || ne(&["capi"]);
    let (dis_capi, ic_capi) = (ne(&["dis", "capi"]) || ne(&["dis", "cap"]), ne(&["ic", "capi"]) || ne(&["ic", "cap"]));
    let et_yazili = ne(&["et", "kalinlik"]);
    let (kalin, yuksek, boyu, uzun, eni) =
        (ne(&["kalinlik"]), ne(&["yukseklik"]), ne(&["boy"]), ne(&["uzunluk"]), ne(&["en"]));
    if !(cap || dis_capi || ic_capi || et_yazili || kalin || yuksek || boyu || uzun || eni) {
        return None;
    }
    match &mut p.govde {
        Govde::Plaka { kalinlik, .. } if kalin || yuksek => *kalinlik = yeni,
        Govde::Plaka { boy, .. } if boyu => *boy = yeni,
        Govde::Plaka { en, .. } if eni => *en = yeni,
        Govde::Plaka { .. } if uzun => return hata("Eni mi boyu mu? Ör. \"boyunu 80 yap\"."),
        Govde::Silindir { cap: c, .. } if cap || dis_capi => *c = yeni,
        Govde::Silindir { boy, .. } if boyu || uzun || yuksek || kalin => *boy = yeni,
        Govde::Boru { boy, .. } | Govde::LProfil { boy, .. } if boyu || uzun || yuksek => *boy = yeni,
        Govde::Boru { dis_cap, .. } if dis_capi => *dis_cap = yeni,
        Govde::Boru { ic_cap, et, .. } if ic_capi => (*ic_cap, *et) = (Some(yeni), None),
        Govde::Boru { ic_cap, et, .. } if et_yazili => (*ic_cap, *et) = (None, Some(yeni)),
        Govde::Boru { .. } if cap => return hata("Dış çap mı iç çap mı? Ör. \"dış çapını 50 yap\"."),
        Govde::Boru { .. } if kalin => return hata("Boyu mu, et kalınlığı mı? Ör. \"et kalınlığını 5 yap\"."),
        Govde::LProfil { et, .. } if kalin || et_yazili => *et = yeni,
        Govde::Mil { kademeler } if kademeler.len() == 1 && cap => kademeler[0].cap = yeni,
        Govde::Mil { kademeler } if kademeler.len() == 1 && (boyu || uzun) => kademeler[0].boy = yeni,
        Govde::Mil { .. } => return hata("Milde hangi kademe olduğunu bilemedim; tarifi yeni ölçülerle baştan söyle."),
        _ => return hata("Bu parçada öyle bir ölçü yok."),
    }
    Some(Ok(p))
}

#[cfg(test)]
mod testler {
    use super::super::parca::{dogrula, ozet};
    use super::super::tarif;
    use super::*;

    fn parca(t: &str) -> Parca {
        tarif::yerel(t).unwrap().unwrap()
    }

    #[test]
    fn duzenleme_cumleleri() {
        let plaka = parca("100x60x10 plaka");
        for (m, o) in [
            ("ortasına 8'lik delik aç", "100×60×10 mm plaka; 1 delik Ø8 boydan, merkezde"),
            ("ortasına 8 lik bir delik açar mısın?", "100×60×10 mm plaka; 1 delik Ø8 boydan, merkezde"),
            ("Ajan, ortasına sekizlik delik aç", "100×60×10 mm plaka; 1 delik Ø8 boydan, merkezde"),
            ("plakanın ortasına 5 derinliğinde 12,5 mm delik aç", "100×60×10 mm plaka; 1 delik Ø12,5 5 mm derin, merkezde"),
            ("köşelere 6 mm delik, kenardan 10", "100×60×10 mm plaka; 4 delik Ø6 boydan, köşelerde, kenarlardan 10 mm"),
            ("köşelere 4 tane 4'lük delik aç kenardan 10 mm içeride", "100×60×10 mm plaka; 4 delik Ø4 boydan, köşelerde, kenarlardan 10 mm"),
            ("kenarlarını 2 yuvarla", "100×60×10 mm plaka; tüm dış kenarlar R2 yuvarlama"),
            ("üst kenarlara 1 pah", "100×60×10 mm plaka; üst kenarlar 1×45° pah"),
            ("üst kenarlara bir buçuk pah kır", ""),
            ("köşeleri 5 yuvarla", "100×60×10 mm plaka; köşeler R5"),
            ("ortasına 40x20 5 derinliğinde cep aç", "100×60×10 mm plaka; 40×20 mm cep, 5 mm derin, ortada"),
            ("40'a 20 cep aç, derinliği 5", "100×60×10 mm plaka; 40×20 mm cep, 5 mm derin, ortada"),
            ("kalınlığını 15 yap", "100×60×15 mm plaka"),
            ("kalınlığı on iki olsun", "100×60×12 mm plaka"),
            ("kalınlığını 15'e çıkar", "100×60×15 mm plaka"),
            ("boyunu 80 yap", "100×80×10 mm plaka"),
            ("enini 120 yapar mısın", "120×60×10 mm plaka"),
        ] {
            let y = uygula(m, &plaka);
            if o.is_empty() {
                assert_eq!(y, None, "{m}");
                continue;
            }
            let y = y.unwrap_or_else(|| panic!("{m}")).unwrap();
            dogrula(&y).unwrap();
            assert_eq!(ozet(&y), o, "{m}");
        }
        let delikli = parca("100x60x10 plaka, köşelerde 4 tane 8 mm delik, kenardan 10 mm");
        for m in ["delikleri 10 yap", "deliklerin çapını 10 yap", "delik çapını 10 yap", "delikleri 10'a çıkar"] {
            assert_eq!(uygula(m, &delikli).unwrap().unwrap().delikler[0].cap, 10.0, "{m}");
        }
        for m in ["delikleri kaldır", "delikleri sil", "delikleri çıkar"] {
            assert_eq!(uygula(m, &delikli).unwrap().unwrap(), plaka, "{m}");
        }
        assert!(uygula("deliği kaldır", &delikli).unwrap().unwrap_err().contains("Birden çok"));
        let boru = Parca::yalin(Govde::Boru { dis_cap: 60.0, ic_cap: Some(40.0), et: None, boy: 80.0 });
        assert_eq!(ozet(&uygula("dış çapını 70 yap", &boru).unwrap().unwrap()), "dış Ø70, iç Ø40, boy 80 mm boru");
        assert_eq!(ozet(&uygula("et kalınlığını 5 yap", &boru).unwrap().unwrap()), "dış Ø60, iç Ø50, boy 80 mm boru");
        let sil = parca("çap 40 boy 100 silindir");
        assert_eq!(ozet(&uygula("çapını 50 yap", &sil).unwrap().unwrap()), "Ø50×100 mm silindir");
        assert_eq!(ozet(&uygula("kenarlarını 2 yuvarla", &sil).unwrap().unwrap()), "Ø40×100 mm silindir; iki uç R2 yuvarlama");
    }

    #[test]
    fn eksik_ya_da_uymayan_duzenleme_soylenir() {
        let plaka = parca("100x60x10 plaka");
        for (m, h) in [
            ("köşelere 6 mm delik aç", "kenardan kaç mm"),
            ("köşelere 4 delik aç, kenardan 10", "kaç mm olsun"),
            ("ortasına delik aç", "kaç mm olsun"),
            ("8'lik delik aç", "nereye"),
            ("ortasına 40x20 cep aç", "derin"),
            ("delikleri 10 yap", "delik yok"),
            ("delikleri kaldır", "delik yok"),
            ("çapını 20 yap", "öyle bir ölçü yok"),
            ("boyunu 60 yap", "zaten öyle"),
        ] {
            assert!(uygula(m, &plaka).unwrap_or_else(|| panic!("{m}")).unwrap_err().contains(h), "{m}");
        }
        let pahli = uygula("üst kenarlara 1 pah", &plaka).unwrap().unwrap();
        assert!(uygula("kenarlarını 2 yuvarla", &pahli).unwrap().unwrap_err().contains("birlikte"));
        assert_eq!(uygula("pahı kaldır", &pahli).unwrap().unwrap(), plaka);
    }

    #[test]
    fn baska_cumle_duzenleme_sayilmaz() {
        let plaka = parca("100x60x10 plaka, ortada 8 mm delik");
        for m in [
            "yazı boyunu 80 yap", "sesi 30 yap", "köşeye 6 mm delik aç", "ortasına M8 diş aç", "ortasına 8 mm diş", "delikleri kaç mm yaptın",
            "ortasına 8 mm delik ve kenarlara 2 pah", "ortasına 2 tane 8 mm delik aç", "boyunu 10 uzat", "boyunu 10 düşür", "boyunu yap",
            "köşelere 5 pah", "alt kenarlara 1 pah", "delikleri 10 kaldır", "100x60x10 plaka çiz", "resmin enini 800 yap", "8 yap", "delik",
            "ortasına 1 cm delik aç", "kaldır", "sil", "yap", "aç", "",
        ] {
            assert!(uygula(m, &plaka).is_none_or(|r| m == "delik" && r.is_err()), "{m}");
        }
    }

    #[test]
    fn niyetler() {
        use Niyet::*;
        for (m, n) in [
            ("geri al", Some(Geri { acik: false })), ("Bunu geri alır mısın?", Some(Geri { acik: false })),
            ("son çizimi geri al", Some(Geri { acik: true })), ("son düzenlemeyi geri al", None), ("toplu işi geri al", None),
            ("STL olarak kaydet", Some(Kaydet(Tur::Stl))), ("Parçayı STEP olarak kaydet.", Some(Kaydet(Tur::Step))),
            ("parçayı kaydet", Some(Kaydet(Tur::Parca))), ("kaydet", None), ("bunu kaydet", None), ("belgeyi kaydet", None),
            ("pdf olarak kaydet", None), ("stl step olarak kaydet", None), ("stl nedir", None),
        ] {
            assert_eq!(niyet(m), n, "{m}");
        }
    }
}

#[cfg(test)]
#[test]
fn delik_adedi_cap_sanilmaz() {
    for m in ["ortasına 2 delik aç", "ortasına iki delik aç", "ortasına 3 tane delik aç", "100x60x10 plaka, ortada 2 delik"] {
        assert!(adet_belirsiz(m), "{m}");
    }
    for m in ["ortasına 8 mm delik aç", "ortasına 8'lik delik aç", "ortasına sekizlik delik aç", "köşelere 4 delik", "bir delik aç"] {
        assert!(!adet_belirsiz(m), "{m}");
    }
}
