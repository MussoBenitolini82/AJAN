//! SolidWorks'un temel adimlari konusma diliyle: yeni belge, duzlem secme, eskiz ac/bitir, cizim araci sec.
//! Burada yalniz cumle cozulur; tek yabanci sozcuk bile None (model bakar).

use guvenlik::fold;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BelgeTuru {
    Parca,
    Montaj,
    Resim,
}

/// Ozellik agacindaki sirasiyla ana duzlemler.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Duzlem {
    On,
    Ust,
    Sag,
}

impl Duzlem {
    pub(super) fn ad(self) -> &'static str {
        ["Ön", "Üst", "Sağ"][self as usize]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Arac {
    Cizgi,
    Daire,
    Dikdortgen,
    Yay,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Adim {
    Yeni(BelgeTuru),
    /// None: secili duzlem ya da yuzey.
    Eskiz(Option<Duzlem>),
    Duzlem(Duzlem),
    Arac(Arac),
    Bitir,
}

/// Cumlenin SolidWorks'u anlattigi ne kadar belli?
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Gerek {
    /// "SolidWorks'te …"
    Hic,
    /// "sketch", "düzlem": baska bir CAD programi onde olmasin.
    BaskaCadYok,
    /// "part dosyası": SolidWorks acik olsun.
    Acik,
    /// "yeni parça", "çizgi aracı", "skeç": baska programda da soylenir.
    Onde,
}

/// Cumle soylendiginde ekranda ne var?
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Ortam {
    pub(super) onde: bool,
    pub(super) acik: bool,
    pub(super) baska_cad: bool,
}

/// `exe` kucuk harf dosya adi.
fn baska_cad(exe: &str, baslik: &str) -> bool {
    ["acad", "fusion", "freecad", "inventor", "catia", "cnext", "solidedge", "rhino", "sketchup", "blender", "ugraf", "creo", "xtop"]
        .iter()
        .any(|c| exe.starts_with(c))
        || fold(baslik).contains("onshape")
}

impl Ortam {
    /// `onde`: on pencerenin exe adi ve basligi; `hepsi`: acik pencerelerin exe adlari.
    fn kur<'a>(onde: Option<(&str, &str)>, mut hepsi: impl Iterator<Item = &'a str>) -> Self {
        const SW: &str = "sldworks.exe";
        let sw = onde.is_some_and(|(e, _)| e == SW);
        Self { onde: sw, acik: sw || hepsi.any(|e| e == SW), baska_cad: onde.is_some_and(|(e, b)| baska_cad(e, b)) }
    }

    pub(super) fn oku() -> Self {
        // Testler acik pencerelere bagli olmasin.
        if cfg!(test) {
            return Self::default();
        }
        use ortak::Desktop;
        let d = ogeler::WinDesktop::new();
        let hepsi = d.windows().unwrap_or_default();
        let on = d.foreground().ok().flatten();
        // Yazarken onde Ajan'in kendi penceresi vardir: kullanicinin programi onun hemen altindakidir.
        // `windows` Ajan'in kendi pencerelerini zaten vermez ve ustten alta siralidir.
        let on = on.as_ref().filter(|w| w.pid != std::process::id()).or(hepsi.first());
        Self::kur(on.map(|w| (w.exe.as_str(), w.title.as_str())), hepsi.iter().map(|w| w.exe.as_str()))
    }

    fn uyar(self, g: Gerek) -> bool {
        match g {
            Gerek::Hic => true,
            Gerek::BaskaCadYok => !self.baska_cad,
            Gerek::Acik => self.onde || self.acik && !self.baska_cad,
            Gerek::Onde => self.onde,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ek {
    Yalin,
    /// "sketch'i"
    Belirtme,
    /// "line'a"
    Yonelme,
    /// "düzlemde"
    Bulunma,
    /// "sketch'ten"
    Ayrilma,
}
use Ek::*;

fn ek(e: &str) -> Option<Ek> {
    Some(match e {
        "" => Yalin,
        "i" | "u" | "yi" | "yu" | "ni" | "nu" | "ini" | "unu" => Belirtme,
        "e" | "a" | "ye" | "ya" | "ne" | "na" | "ine" | "ina" | "une" | "una" => Yonelme,
        "de" | "da" | "te" | "ta" | "nde" | "nda" | "inde" | "unda" => Bulunma,
        "den" | "dan" | "ten" | "tan" => Ayrilma,
        _ => return None,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kok {
    Solid,
    Yon(Duzlem),
    Duzlem,
    Yuzey,
    Bu,
    Bura,
    Uzeri,
    Yeni,
    /// `true`: Ingilizce adiyla soylendi.
    Belge(BelgeTuru, bool),
    Teknik,
    Resim,
    Dosya,
    /// `true`: "skeç"; komedi skeci de olabilir.
    Eskiz(bool),
    Arac(Arac),
    AracAdi,
    Ac,
    Baslat,
    Basla,
    Ciz,
    Bitir,
    Cik,
    Sec,
    Gec,
    Al,
}

const ISIMLER: &[(&str, Kok)] = &[
    ("solidworks", Kok::Solid),
    ("on", Kok::Yon(Duzlem::On)),
    ("front", Kok::Yon(Duzlem::On)),
    ("ust", Kok::Yon(Duzlem::Ust)),
    ("top", Kok::Yon(Duzlem::Ust)),
    ("sag", Kok::Yon(Duzlem::Sag)),
    ("right", Kok::Yon(Duzlem::Sag)),
    ("duzlem", Kok::Duzlem),
    ("plane", Kok::Duzlem),
    ("yuzey", Kok::Yuzey),
    ("yuz", Kok::Yuzey),
    ("parca", Kok::Belge(BelgeTuru::Parca, false)),
    ("part", Kok::Belge(BelgeTuru::Parca, true)),
    ("montaj", Kok::Belge(BelgeTuru::Montaj, false)),
    ("assembly", Kok::Belge(BelgeTuru::Montaj, true)),
    ("drawing", Kok::Belge(BelgeTuru::Resim, true)),
    ("resim", Kok::Resim),
    ("sketch", Kok::Eskiz(false)),
    ("eskiz", Kok::Eskiz(false)),
    ("skec", Kok::Eskiz(true)),
    ("cizgi", Kok::Arac(Arac::Cizgi)),
    ("line", Kok::Arac(Arac::Cizgi)),
    ("daire", Kok::Arac(Arac::Daire)),
    ("cember", Kok::Arac(Arac::Daire)),
    ("circle", Kok::Arac(Arac::Daire)),
    ("dikdortgen", Kok::Arac(Arac::Dikdortgen)),
    ("rectangle", Kok::Arac(Arac::Dikdortgen)),
    ("yay", Kok::Arac(Arac::Yay)),
    ("arc", Kok::Arac(Arac::Yay)),
    ("arac", Kok::AracAdi),
    ("tool", Kok::AracAdi),
    ("komut", Kok::AracAdi),
    ("alet", Kok::AracAdi),
];

fn sozcuk(k: &str) -> Option<(Kok, Ek)> {
    let kok = match k {
        "yeni" => Kok::Yeni,
        "teknik" => Kok::Teknik,
        "bu" | "su" | "secili" | "sectigim" => Kok::Bu,
        "buraya" | "burada" => Kok::Bura,
        "uzerinde" | "uzerine" | "ustunde" | "ustune" => Kok::Uzeri,
        // "dosyasını" var olan dosyayi anlatir.
        "dosya" | "dosyasi" | "belge" | "belgesi" => Kok::Dosya,
        "ac" | "acar" | "acsana" | "olustur" | "olusturur" | "olustursana" => Kok::Ac,
        "baslat" | "baslatir" | "baslatsana" => Kok::Baslat,
        "basla" | "baslar" => Kok::Basla,
        "ciz" | "cizer" | "cizsene" => Kok::Ciz,
        "bitir" | "bitirir" | "bitirsene" | "kapat" | "kapatir" | "kapatsana" | "tamamla" | "tamamlar" => Kok::Bitir,
        "cik" | "cikar" | "ciksana" => Kok::Cik,
        "sec" | "secer" | "secsene" | "secip" => Kok::Sec,
        "gec" | "gecer" | "gecsene" => Kok::Gec,
        "al" | "alir" => Kok::Al,
        _ => {
            return ISIMLER.iter().find_map(|(ad, kok)| {
                let kalan = k.strip_prefix(ad)?;
                Some((*kok, ek(kalan.strip_prefix('\'').unwrap_or(kalan))?))
            })
        }
    };
    Some((kok, Yalin))
}

fn sozcukler(metin: &str) -> Option<Vec<(Kok, Ek)>> {
    if metin.trim_start().starts_with('/') || metin.contains('\n') || metin.chars().count() > 120 {
        return None;
    }
    let f = fold(metin).replace(['’', '‘', '`', '´'], "'");
    let mut v: Vec<(Kok, Ek)> = vec![];
    for k in f.split_whitespace().map(|k| k.trim_matches(['.', ',', '!', '?', ';', ':', '"', '“', '”', '\'', '…'])) {
        if matches!(k, "" | "lutfen" | "ajan" | "hadi" | "haydi" | "hey" | "simdi" | "tamam" | "bana" | "bir" | "bi" | "ve" | "misin" | "musun") {
            continue;
        }
        // Ses tanima eki ayri yazabilir: "line a geç", "solidworks te".
        if let (Some((_, e)), true) = (v.last_mut(), k.len() <= 3) {
            if let Some(y) = ek(k) {
                if *e == Yalin {
                    *e = y;
                } else if !matches!(k, "de" | "da") {
                    return None;
                }
                continue;
            }
        }
        let s = sozcuk(k)?;
        match (v.last(), s) {
            (Some((Kok::Teknik, _)), (Kok::Resim, e)) => *v.last_mut()? = (Kok::Belge(BelgeTuru::Resim, false), e),
            _ => v.push(s),
        }
    }
    Some(v)
}

/// Bastaki duzlem sozu ("ön düzlemde", "bu yüzeye") ve kalani.
fn duzlem_basi(v: &[(Kok, Ek)]) -> (Option<Duzlem>, &[(Kok, Ek)]) {
    match v {
        [(Kok::Yon(d), Yalin), (Kok::Duzlem, Yalin), (Kok::Uzeri, _), k @ ..]
        | [(Kok::Yon(d), Yalin), (Kok::Duzlem, Yalin | Belirtme), (Kok::Sec, _), k @ ..]
        | [(Kok::Yon(d), Yalin), (Kok::Duzlem, Yalin | Bulunma | Yonelme), k @ ..] => (Some(*d), k),
        [(Kok::Bu, _), (Kok::Duzlem | Kok::Yuzey, Bulunma | Yonelme), k @ ..]
        | [(Kok::Bu, _), (Kok::Duzlem | Kok::Yuzey, Yalin), (Kok::Uzeri, _), k @ ..]
        | [(Kok::Bura, _), k @ ..] => (None, k),
        _ => (None, v),
    }
}

/// Yeni eskiz istegi mi; "skeç" diye mi soylendi. "sketch'i aç" var olan eskizi de anlatabilir, sayilmaz.
fn eskiz_ac(v: &[(Kok, Ek)]) -> Option<bool> {
    let v = if let [(Kok::Yeni, _), k @ ..] = v { k } else { v };
    match v {
        [(Kok::Eskiz(s), Yalin), (Kok::Ac | Kok::Baslat | Kok::Ciz, _)] => Some(*s),
        [(Kok::Eskiz(s), Belirtme), (Kok::Baslat, _)] | [(Kok::Eskiz(s), Yonelme), (Kok::Basla, _)] => Some(*s),
        _ => None,
    }
}

pub(super) fn coz(metin: &str) -> Option<(Adim, Gerek)> {
    let mut v = sozcukler(metin)?;
    let solid = v.iter().position(|(k, _)| *k == Kok::Solid);
    if let Some(i) = solid {
        // "SolidWorks'ü aç" programin kendisidir.
        let e = v.remove(i).1;
        if !(e == Bulunma || e == Yalin && i == 0) {
            return None;
        }
    }
    let skec = |s: bool| if s { Gerek::Onde } else { Gerek::BaskaCadYok };
    let (adim, gerek) = match &v[..] {
        [(Kok::Yon(d), Yalin), (Kok::Duzlem, Yalin | Belirtme), (Kok::Sec, _)] => (Adim::Duzlem(*d), Gerek::BaskaCadYok),
        [(Kok::Eskiz(s), Yalin | Belirtme), (Kok::Bitir, _)] | [(Kok::Eskiz(s), Ayrilma), (Kok::Cik, _)] => (Adim::Bitir, skec(*s)),
        [(Kok::Arac(a), Yalin), (Kok::AracAdi, _), (Kok::Sec | Kok::Ac | Kok::Al | Kok::Gec | Kok::Baslat, _)]
        | [(Kok::Arac(a), Yalin), (Kok::Sec, _)]
        | [(Kok::Arac(a), Yonelme), (Kok::Gec, _)] => (Adim::Arac(*a), Gerek::Onde),
        [bas @ .., (Kok::Ac | Kok::Baslat, _)] if matches!(bas, [(Kok::Yeni, _), (Kok::Belge(..), _), ..] | [(Kok::Belge(..), _), ..]) => {
            let bas = if let [(Kok::Yeni, _), k @ ..] = bas { k } else { bas };
            match bas {
                [(Kok::Belge(t, ing), Yalin), (Kok::Dosya, _)] => (Adim::Yeni(*t), if *ing { Gerek::Acik } else { Gerek::Onde }),
                [(Kok::Belge(t, _), Yalin)] => (Adim::Yeni(*t), Gerek::Onde),
                _ => return None,
            }
        }
        // "sketch aç ön düzlemde"
        [bas @ .., (Kok::Yon(d), Yalin), (Kok::Duzlem, Bulunma | Yonelme)] => {
            eskiz_ac(bas)?;
            (Adim::Eskiz(Some(*d)), Gerek::BaskaCadYok)
        }
        v => {
            let (d, kalan) = duzlem_basi(v);
            let s = eskiz_ac(kalan)?;
            (Adim::Eskiz(d), skec(s && d.is_none()))
        }
    };
    Some((adim, if solid.is_some() { Gerek::Hic } else { gerek }))
}

/// Cumle SolidWorks adimi mi? `ortam` yalniz gerekirse okunur.
pub(super) fn uyar(metin: &str, ortam: impl FnOnce() -> Ortam) -> bool {
    coz(metin).is_some_and(|(_, g)| g == Gerek::Hic || ortam().uyar(g))
}

/// "Hangi düzlemde?" sorusunun cevabi: "ön", "ön düzlemde", "front plane".
pub(super) fn yalin_duzlem(metin: &str) -> Option<Duzlem> {
    // fold "ön" ile "on"u birlestirir; eki ayirir: "öne, önde" ama "ona, onda".
    let harfler: String = fold(metin).chars().filter(|c| c.is_alphabetic()).collect();
    if matches!(harfler.as_str(), "ona" | "onda" | "topa" | "topta") {
        return None;
    }
    match sozcukler(metin)?[..] {
        [(Kok::Yon(d), Yalin | Yonelme | Bulunma)] | [(Kok::Yon(d), Yalin), (Kok::Duzlem, _)] => Some(d),
        _ => None,
    }
}

#[cfg(test)]
mod testler {
    use super::*;

    const ONDE: Ortam = Ortam { onde: true, acik: true, baska_cad: false };
    const ARKADA: Ortam = Ortam { onde: false, acik: true, baska_cad: false };
    const YOK: Ortam = Ortam { onde: false, acik: false, baska_cad: false };
    const BASKA: Ortam = Ortam { onde: false, acik: true, baska_cad: true };

    #[test]
    fn adimlar_cozulur() {
        use Adim::*;
        use BelgeTuru::*;
        for (m, a) in [
            ("yeni parça aç", Yeni(Parca)),
            ("Yeni bir parça açar mısın?", Yeni(Parca)),
            ("part dosyası aç", Yeni(Parca)),
            ("yeni part dosyası oluştur", Yeni(Parca)),
            ("SolidWorks'te yeni parça aç.", Yeni(Parca)),
            ("solidworks te yeni parça aç", Yeni(Parca)),
            ("yeni montaj aç", Yeni(Montaj)),
            ("montaj dosyası oluştur", Yeni(Montaj)),
            ("yeni assembly aç", Yeni(Montaj)),
            ("yeni teknik resim aç", Yeni(Resim)),
            ("teknik resim dosyası aç", Yeni(Resim)),
            ("sketch aç", Eskiz(None)),
            ("Ajan, sketch açsana", Eskiz(None)),
            ("skeç başlat", Eskiz(None)),
            ("eskiz çiz", Eskiz(None)),
            ("yeni bir eskiz oluştur", Eskiz(None)),
            ("sketch'e başla", Eskiz(None)),
            ("seçili yüzeyde sketch aç", Eskiz(None)),
            ("bu düzleme sketch aç", Eskiz(None)),
            ("ön düzlemde sketch aç", Eskiz(Some(super::Duzlem::On))),
            ("Ön düzleme yeni bir sketch açar mısın?", Eskiz(Some(super::Duzlem::On))),
            ("üst düzlemde skeç aç", Eskiz(Some(super::Duzlem::Ust))),
            ("top plane'de sketch aç", Eskiz(Some(super::Duzlem::Ust))),
            ("front plane üzerinde eskiz başlat", Eskiz(Some(super::Duzlem::On))),
            ("right plane de sketch aç", Eskiz(Some(super::Duzlem::Sag))),
            ("ön düzlemi seç ve sketch aç", Eskiz(Some(super::Duzlem::On))),
            ("sketch aç sağ düzlemde", Eskiz(Some(super::Duzlem::Sag))),
            ("ön düzlemi seç", Adim::Duzlem(super::Duzlem::On)),
            ("üst düzlemi seçer misin", Adim::Duzlem(super::Duzlem::Ust)),
            ("sağ düzlemini seç", Adim::Duzlem(super::Duzlem::Sag)),
            ("front plane'i seç", Adim::Duzlem(super::Duzlem::On)),
            ("çizgi aracını seç", Arac(super::Arac::Cizgi)),
            ("line'a geç", Arac(super::Arac::Cizgi)),
            ("line a geç", Arac(super::Arac::Cizgi)),
            ("daire aracına geç", Arac(super::Arac::Daire)),
            ("circle tool'u seç", Arac(super::Arac::Daire)),
            ("dikdörtgen komutunu aç", Arac(super::Arac::Dikdortgen)),
            ("yay aracını al", Arac(super::Arac::Yay)),
            ("rectangle seç", Arac(super::Arac::Dikdortgen)),
            ("sketch'i bitir", Bitir),
            ("sketchi kapat", Bitir),
            ("eskizi tamamla", Bitir),
            ("sketch'ten çık", Bitir),
            ("skeçten çıkar mısın", Bitir),
        ] {
            assert_eq!(coz(m).map(|x| x.0), Some(a), "{m}");
            assert!(uyar(m, || ONDE), "{m}");
        }
    }

    #[test]
    fn baska_cumle_adim_sayilmaz() {
        for m in [
            "", "aç", "yeni", "yeni dosya aç", "SolidWorks'te yeni dosya aç", "SolidWorks aç", "SolidWorks'ü aç", "parçayı aç", "parça dosyasını aç",
            "part 2 aç", "yeni parça çal", "sonraki parça", "yeni sekme aç", "sketchup aç", "sketch", "sketch açma", "sketch nasıl açılır", "sketch'i aç",
            "sketch'i sil", "sketch'i iptal et", "sketch 2'yi düzenle", "ön düzlemi gizle", "düzlemi seç", "ön düzlemde daire çiz", "ön planı seç",
            "yeni düzlem oluştur", "ön yüzü seç", "çizgi çiz", "50 mm daire çiz", "çizgiyi seç", "çizgi aç", "line uygulamasını aç", "daire aracını kapat",
            "teknik destek aç", "resim aç", "yeni resim aç", "100x60x10 plaka çiz", "sketch aç ve 50 mm daire çiz", "yeni parça aç ve kaydet",
            "ön düzlemde sketch aç sonra çizgi çiz", "ortasına 8 mm delik aç", "/ciz sketch aç", "sketch aç\nyeni parça aç", "SolidWorks'ten sketch aç",
        ] {
            assert_eq!(coz(m), None, "{m}");
        }
    }

    #[test]
    fn baska_programda_yakalanmaz() {
        // (cumle, arkada acikken, kapaliyken, baska CAD ondeyken)
        for (m, arka, yok, baska) in [
            ("yeni parça aç", false, false, false),
            ("part aç", false, false, false),
            ("yeni montaj aç", false, false, false),
            ("yeni teknik resim aç", false, false, false),
            ("çizgi aracını seç", false, false, false),
            ("line'a geç", false, false, false),
            ("skeç aç", false, false, false),
            ("skeci kapat", false, false, false),
            ("part dosyası aç", true, false, false),
            ("sketch aç", true, true, false),
            ("ön düzlemde skeç aç", true, true, false),
            ("ön düzlemi seç", true, true, false),
            ("eskizi bitir", true, true, false),
            ("SolidWorks'te yeni parça aç", true, true, true),
            ("SolidWorks'te çizgi aracını seç", true, true, true),
        ] {
            assert_eq!([uyar(m, || ARKADA), uyar(m, || YOK), uyar(m, || BASKA)], [arka, yok, baska], "{m}");
        }
        // Ilgisiz cumlede pencerelere hic bakilmaz.
        assert!(!uyar("yeni dosya aç", || panic!("ortam okunmamali")));
    }

    #[test]
    fn ortam_on_pencereden_kurulur() {
        let hepsi = || ["chrome.exe", "sldworks.exe"].into_iter();
        assert_eq!(Ortam::kur(Some(("sldworks.exe", "Parça1")), hepsi()), ONDE);
        assert_eq!(Ortam::kur(Some(("chrome.exe", "YouTube")), hepsi()), ARKADA);
        assert_eq!(Ortam::kur(Some(("chrome.exe", "Part Studio | Onshape")), hepsi()), BASKA);
        assert_eq!(Ortam::kur(Some(("fusion360.exe", "Untitled")), hepsi()), BASKA);
        assert_eq!(Ortam::kur(None, std::iter::empty()), YOK);
    }

    #[test]
    fn duzlem_cevabi() {
        for (m, d) in [("Ön.", Duzlem::On), ("ön düzlem", Duzlem::On), ("üst düzlemde", Duzlem::Ust), ("right plane", Duzlem::Sag), ("öne", Duzlem::On), ("Önde", Duzlem::On), ("top", Duzlem::Ust)] {
            assert_eq!(yalin_duzlem(m), Some(d), "{m}");
        }
        for m in ["", "düzlem", "evet", "ön kapı", "ön düzlemi sil", "10", "ona", "Onda.", "topa", "topta", "on a"] {
            assert_eq!(yalin_duzlem(m), None, "{m}");
        }
    }
}
