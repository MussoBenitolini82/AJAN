//! Mesaj ve yazdirma cumleleri. Emin olunmayan her cumle None doner ve modele gider.
use super::{Hedef, Is};
use crate::aninda::{uygulama_basi, Ek};
use guvenlik::fold;
use karar::{karar_ver, Karar, Seviye};

/// Yazma alani taninabilen programlar.
const YAZILAN: &[&str] = &["Not Defteri", "Antigravity", "Claude"];
/// Alici once, sonra kesmesiz ek: "anneme". Ardindan baska bir "Ankara'ya" gelse de alici budur.
pub(super) const YAKINLAR: &[&str] = &[
    "annem", "babam", "ablam", "abim", "agabeyim", "kardesim", "teyzem", "halam", "dayim", "amcam", "yengem", "anneannem", "babaannem",
    "dedem", "esim", "karim", "kocam", "sevgilim", "askim", "bebim", "kankam", "hocam", "kuzenim", "patronum", "arkadasim", "canim",
];
/// Kisi adi olamayan yonelmeler.
const KISI_DEGIL: &[&str] = &[
    "herkese", "ona", "buna", "suna", "bana", "sana", "bize", "size", "onlara", "bunlara", "hepsine", "birine", "gruba", "kendime",
    "kendine", "hemen", "sonra", "yarina", "aksama", "sabaha", "gece", "once", "daha", "para", "nasila", "numarasina", "numaraya", "merhaba",
];
/// "gonder" ile gelirse metin degil, dosyadir.
const DOSYA: &[&str] = &[
    "dosya", "foto", "resim", "resm", "video", "belge", "konum", "ekran", "goruntu", "link", "pdf", "fatura", "ses kayd", "kayd", "sarki",
    "cikartma", "sticker", "rapor", "odev", "numara",
];
/// Metnin icinde ikinci bir is olabilecegini gosteren sozcukler.
const IKINCI_IS: &[&str] = &[
    "yaz", "yazip", "gonder", "gonderip", "yolla", "yollayip", "ac", "acip", "kapat", "kapatip", "gonderme", "yazma", "diye",
];

pub(super) struct Soz<'a> {
    metin: &'a str,
    /// (bas, son) bayt konumlari
    yer: Vec<(usize, usize)>,
    pub(super) s: Vec<String>,
}

impl<'a> Soz<'a> {
    pub(super) fn yeni(metin: &'a str) -> Self {
        let bas = metin.as_ptr() as usize;
        let ham: Vec<&str> = metin.split_whitespace().collect();
        let yer = ham.iter().map(|w| (w.as_ptr() as usize - bas, w.as_ptr() as usize - bas + w.len())).collect();
        let s = ham
            .iter()
            .map(|w| {
                let f = fold(w).replace(['’', '‘', '`', '´'], "'");
                f.trim_matches(|c: char| ".,!?:;…\"“”'".contains(c)).to_string()
            })
            .collect();
        Soz { metin, yer, s }
    }
    pub(super) fn len(&self) -> usize {
        self.s.len()
    }
    pub(super) fn ham(&self, i: usize) -> &'a str {
        &self.metin[self.yer[i].0..self.yer[i].1]
    }
    pub(super) fn ara(&self, a: usize, b: usize) -> &'a str {
        if a >= b { "" } else { &self.metin[self.yer[a].0..self.yer[b - 1].1] }
    }
    fn var(&self, i: usize, l: &[&str]) -> bool {
        self.s.get(i).is_some_and(|x| l.contains(&x.as_str()))
    }
}

/// "... yaz ama gönderme": modelsiz yol hep gonderir, bu yuzden boyle istek modele kalir.
pub(super) fn gonderme_diyor(v: &Soz) -> bool {
    (0..v.len()).any(|i| {
        v.s[i] == "taslak"
            || ["gonderme", "yollama"].iter().any(|k| v.s[i].strip_prefix(k).is_some_and(|e| matches!(e, "" | "den" | "dan" | "yin" | "sin")))
    })
}

pub fn coz(metin: &str) -> Option<Is> {
    let metin = metin.trim();
    // Satir sonu Enter demektir: mesaji yarida gonderir.
    if metin.starts_with('/') || metin.contains(['\n', '\r', '\t']) || metin.chars().count() > 2000 {
        return None;
    }
    let mut v = Soz::yeni(metin);
    // Yalniz fiilden sonraki "lütfen" ve nokta istege aittir; gerisi yazdirilan metnin sonudur.
    let dolu = v.s.iter().rposition(|x| !matches!(x.as_str(), "lutfen" | "")).map_or(0, |k| k + 1);
    if dolu == 0 || v.var(dolu - 1, &["yaz", "yazsana", "gonder", "gondersene", "yolla", "yollasana", "at", "atsana", "misin", "musun"]) {
        v.s.truncate(dolu);
        v.yer.truncate(dolu);
    }
    let mut i = 0;
    while v.var(i, &["lutfen", "hadi", "ajan", "hey", "simdi", "hemen", "kanka", "abi", "sey"]) {
        i += 1;
    }
    if gonderme_diyor(&v) {
        return None;
    }
    let (ad, ek, n) = match uygulama(&v, i) {
        Some(u) => u,
        None => {
            // "Ahmet'e WhatsApp'tan ... yaz"
            let (alici, j) = alici(&v, i)?;
            let ("WhatsApp", Ek::Bulunma, n) = uygulama(&v, j)? else { return None };
            return mesaj(&v, alici, j + n);
        }
    };
    i += n;
    if ek == Ek::Belirtme {
        if !v.var(i, &["ac", "acip"]) {
            return None;
        }
        i += 1;
        while v.var(i, &["ve", "sonra", "oradan", "oraya", "icine"]) {
            i += 1;
        }
    }
    if ad == "WhatsApp" {
        if ek == Ek::Yonelme {
            return None;
        }
        let (alici, j) = alici(&v, i)?;
        return mesaj(&v, alici, j);
    }
    if !YAZILAN.contains(&ad) || matches!(ek, Ek::Yalin | Ek::Bulunma) {
        return None;
    }
    let g = govde(&v, i).filter(|g| g.acik)?;
    Some(Is { hedef: Hedef::Uygulama(ad), metin: g.metin, gonder: g.gonder && ad != "Not Defteri" })
}

fn uygulama(v: &Soz, i: usize) -> Option<(&'static str, Ek, usize)> {
    let kalan = v.s.get(i..)?.iter().take(6).map(String::as_str).collect::<Vec<_>>();
    let (ad, ek, n) = uygulama_basi(&kalan)?;
    if v.var(i + n, &["uzerinden", "uzerinde"]) && ek == Ek::Yalin {
        return Some((ad, Ek::Bulunma, n + 1));
    }
    Some((ad, ek, n))
}

fn mesaj(v: &Soz, alici: String, i: usize) -> Option<Is> {
    let g = govde(v, i)?;
    if !g.acik {
        // Uretilecek metin, soru ya da riskli sozcuk: model karar versin.
        if !matches!(karar_ver(v.metin), Karar::Model { seviye: Seviye::Kolay, .. }) {
            return None;
        }
        let t = Soz::yeni(&g.metin);
        let bas = t.s.first()?.as_str();
        let gecikme = t.len() > 2 && bas.parse::<u32>().is_ok() && t.var(1, &["dakika", "dk", "saat", "saniye", "gun"]) && t.var(2, &["sonra"]);
        if gecikme
            // "Ahmet'e değil Mehmet'e", "Ahmet'e ya da Mehmet'e": alici belli degil.
            || matches!(bas, "degil" | "veya" | "yahut" | "yoksa") || bas == "ya" && t.var(1, &["da"])
            || matches!(bas, "ve" | "ile" | "de" | "da" | "her" | "bu" | "su" | "bunu" | "sunu" | "saat")
            || !YAKINLAR.contains(&fold(&alici).as_str()) && kesmeli(t.ham(0)).is_some_and(|(_, e)| yonelme(&e))
            || t.s.iter().any(|x| IKINCI_IS.contains(&x.as_str()) || x.starts_with("mesaj"))
            || g.gonder && t.s.iter().any(|x| DOSYA.iter().any(|d| x.starts_with(d)))
        {
            return None;
        }
    }
    Some(Is { hedef: Hedef::WhatsApp(alici), metin: g.metin, gonder: true })
}

pub(super) struct Govde {
    pub(super) metin: String,
    gonder: bool,
    /// Metnin nerede baslayip bittigi acikca soylendi ("şunu yaz:", "... diye yaz", tirnak).
    pub(super) acik: bool,
}

/// `i`deki fiil: (sozcuk sayisi, gonderme mi)
fn fiil(v: &Soz, i: usize) -> Option<(usize, bool)> {
    let iki = |a: &[&str]| v.var(i, a) && v.var(i + 1, &["misin", "musun"]);
    if v.var(i, &["yazip", "yaz"]) && v.var(i + 1, &["gonder", "yolla"]) {
        return Some((2, true));
    }
    if v.var(i, &["yaz"]) && v.var(i + 1, &["ve"]) && v.var(i + 2, &["gonder", "yolla"]) {
        return Some((3, true));
    }
    if v.var(i, &["mesaj"]) && v.var(i + 1, &["at", "atsana", "gonder", "yolla"]) {
        return Some((2, true));
    }
    if v.var(i, &["mesaj"]) && v.var(i + 1, &["yaz"]) {
        return Some((2, false));
    }
    if iki(&["yazar", "yazabilir"]) {
        return Some((2, false));
    }
    if iki(&["gonderir", "gonderebilir", "yollar", "yollayabilir"]) {
        return Some((2, true));
    }
    if v.var(i, &["yaz", "yazsana"]) {
        return Some((1, false));
    }
    v.var(i, &["gonder", "gondersene", "yolla", "yollasana"]).then_some((1, true))
}

pub(super) fn govde(v: &Soz, i: usize) -> Option<Govde> {
    let n = v.len();
    // "şunu yaz: ...", "yaz ki ...", "de ki ..."
    let sunu = v.var(i, &["sunu", "sunlari", "soyle"]);
    let j = i + sunu as usize;
    let on = if v.var(j, &["de"]) && v.var(j + 1, &["ki"]) { Some((1, false)) } else { fiil(v, j) };
    if let Some((k, gonder)) = on {
        let mut m = j + k;
        let iki_nokta = v.ham(m - 1).ends_with(':') || v.metin[v.yer[m - 1].1..].trim_start().starts_with(':');
        let ki = v.var(m, &["ki"]);
        m += ki as usize;
        if !(sunu || iki_nokta || ki) || m >= n {
            return None;
        }
        // Konusma tanima iki noktayi bazen ayri yazar.
        let (metin, sonda) = sondaki_gonder(v.ara(m, n).trim_start_matches(':'));
        return bitir(metin, gonder || sonda, true);
    }
    // "... [diye] yaz"
    let (son, gonder) = (i + 1..n).rev().take(3).find_map(|b| fiil(v, b).filter(|(k, _)| b + k == n).map(|(_, g)| (b, g))).or_else(|| {
        (n >= 2 && v.var(n - 1, &["at"]) && v.var(n - 2, &["diye"])).then_some((n - 1, true))
    })?;
    // "bir mesaj yaz", "yazıp gönder" gibi uzun bicim en soldan baslar.
    let son = (i + 1..son).rev().take(2).filter(|b| fiil(v, *b).is_some_and(|(k, _)| b + k == n)).last().unwrap_or(son);
    let gonder = gonder || fiil(v, son).is_some_and(|(_, g)| g);
    let mut b = son;
    if v.var(b - 1, &["bir"]) && v.var(b, &["mesaj"]) {
        b -= 1;
    }
    let diye = b > i && v.var(b - 1, &["diye"]);
    b -= diye as usize;
    if b <= i {
        return None;
    }
    let ham = v.ara(i, b);
    let tirnak = tirnaksiz(ham) != ham;
    bitir(ham, gonder, diye || tirnak)
}

/// "... ve gönder" sonda ise metnin parcasi degil, istektir.
fn sondaki_gonder(m: &str) -> (&str, bool) {
    let v = Soz::yeni(m);
    let n = v.len();
    if n > 2 && v.var(n - 1, &["gonder", "yolla"]) && v.var(n - 2, &["ve", "sonra"]) {
        let bas = if n > 3 && v.var(n - 3, &["ve"]) { n - 3 } else { n - 2 };
        return (v.ara(0, bas).trim_end_matches(','), true);
    }
    (m, false)
}

fn bitir(m: &str, gonder: bool, acik: bool) -> Option<Govde> {
    let metin = tirnaksiz(m).trim().to_string();
    metin.chars().any(char::is_alphanumeric).then_some(Govde { metin, gonder, acik })
}

fn tirnaksiz(m: &str) -> &str {
    let m = m.trim();
    for (a, b) in [('"', '"'), ('“', '”'), ('\'', '\''), ('‘', '’')] {
        if let Some(ic) = m.strip_prefix(a).and_then(|x| x.strip_suffix(b)) {
            if !ic.contains([a, b]) {
                return ic;
            }
        }
    }
    m
}

pub(super) fn kesmeli(w: &str) -> Option<(&str, String)> {
    let (a, b) = w.split_once(['\'', '’', '‘', '`', '´'])?;
    Some((a, fold(b)))
}

pub(super) fn yonelme(ek: &str) -> bool {
    matches!(ek, "e" | "a" | "ye" | "ya" | "ne" | "na")
}

/// "0551 111 22 33'e", "05511112233 numarasına". Bittigi yer acikca belli degilse None.
fn numara_alici(v: &Soz, i: usize) -> Option<(String, usize)> {
    for k in i..v.len().min(i + 6) {
        if let Some((son, ek)) = kesmeli(v.ham(k)) {
            let bas = v.ara(i, k);
            let n = if bas.is_empty() { son.to_string() } else { format!("{bas} {son}") };
            return (yonelme(&ek) && super::numara(&n).is_some()).then_some((n, k + 1));
        }
        if k > i && v.var(k, &["numarasina", "numaraya", "nolu", "numarali"]) {
            let j = k + 1 + (v.var(k, &["nolu", "numarali"]) && v.var(k + 1, &["numaraya", "telefona", "kisiye"])) as usize;
            let n = v.ara(i, k).to_string();
            return super::numara(&n).map(|_| (n, j));
        }
        if !v.ham(k).chars().all(|c| c.is_ascii_digit() || "+()-".contains(c)) {
            return None;
        }
    }
    None
}

/// Alici adi (eki atilmis, yazildigi gibi) ve sonraki sozcugun yeri.
pub(super) fn alici(v: &Soz, i: usize) -> Option<(String, usize)> {
    if i >= v.len() {
        return None;
    }
    if v.var(i, &["kendime"]) {
        return Some((super::KENDIM.into(), i + 1));
    }
    if v.var(i, &["kendi"]) && v.var(i + 1, &["kendime", "numarama", "sohbetime"]) {
        return Some((super::KENDIM.into(), i + 2));
    }
    if v.ham(i).starts_with(|c: char| c.is_ascii_digit() || "+(".contains(c)) {
        return numara_alici(v, i);
    }
    if let Some(k) = eksiz(v.ham(i)).filter(|k| YAKINLAR.contains(&fold(k).as_str())) {
        return Some((k, i + 1));
    }
    let birlestir = |k: usize, son: &str| {
        let bas = v.ara(i, k);
        if bas.is_empty() { son.to_string() } else { format!("{bas} {son}") }
    };
    let uygun = |k: usize| !v.ham(k).ends_with([',', ':', '.', ';', '?', '!']) && !v.var(k, &["ve", "ile", "veya", "ya", "sunu", "diye", "yaz", "mesaj"]);
    for k in i..v.len().min(i + 4) {
        if let Some((ad, ek)) = kesmeli(v.ham(k)) {
            return (yonelme(&ek) && ad.chars().count() >= 2 && ad.chars().all(char::is_alphanumeric)).then(|| (birlestir(k, ad), k + 1));
        }
        if !uygun(k) {
            break;
        }
    }
    for k in i..v.len().min(i + 2) {
        if !uygun(k) || KISI_DEGIL.contains(&v.s[k].as_str()) {
            return None;
        }
        if let Some(ad) = eksiz(v.ham(k)) {
            // "merve yılmaza": ilk sozcuk ekli mi, yoksa adin kendisi mi belli degil. "nerede" gibi sozcukler ad degildir.
            // "gelme", "bakma" da emirdir: unsuzden sonraki "m" soyadinda bulunmaz.
            let emir = |x: &str| fold(x).strip_suffix('m').is_some_and(|o| !o.ends_with(['a', 'e', 'i', 'o', 'u']));
            let soyad = |k: usize| eksiz(v.ham(k)).is_some_and(|x| !x.ends_with('d') && !emir(&x)) && !KISI_DEGIL.contains(&v.s[k].as_str());
            if k == i && k + 2 < v.len() && uygun(k + 1) && soyad(k + 1) {
                return None;
            }
            return Some((birlestir(k, &ad), k + 1));
        }
    }
    None
}

/// Kesmesiz yonelme ekini atar: "ahmete" -> "ahmet", "ayşeye" -> "ayşe". Unlu uyumu tutmuyorsa None.
fn eksiz(w: &str) -> Option<String> {
    let c: Vec<char> = w.chars().collect();
    if !c.iter().all(|x| x.is_alphabetic()) {
        return None;
    }
    let kucuk = |x: char| match x {
        'I' => 'ı',
        'İ' => 'i',
        x => x.to_lowercase().next().unwrap_or(x),
    };
    let unlu = |x: char| "aıoueiöü".contains(kucuk(x));
    let (ek, mut kok) = c.split_last()?;
    let ek = kucuk(*ek);
    if kok.len() > 3 && kucuk(kok[kok.len() - 1]) == 'y' && unlu(kok[kok.len() - 2]) {
        kok = &kok[..kok.len() - 1];
    }
    let son = kucuk(*kok.iter().rev().find(|x| unlu(**x))?);
    let uyar = if "aıou".contains(son) { ek == 'a' } else { ek == 'e' };
    (uyar && kok.len() >= 3).then(|| kok.iter().collect())
}
