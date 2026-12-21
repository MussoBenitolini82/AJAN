//! Aninda taninmayan komut icin karar: hangi model, ekranin nesi, yoksa once soru mu.
//! Yalniz acikca kolay olan hizli modele gider; supheli her sey guclu modele.
//! Risk karari burada verilmez: guvenlik katmani her eylemi ayrica denetler.
use guvenlik::fold;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Seviye {
    Kolay,
    Zor,
}
impl Seviye {
    /// Varsayilan Gemini model adi.
    pub fn model(self) -> &'static str {
        match self {
            Seviye::Kolay => "gemini-2.5-flash",
            Seviye::Zor => "gemini-2.5-pro",
        }
    }
}

/// Modele bastan verilecek ekran bilgisi; model gerekirse fazlasini kendi ister.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ekran {
    Yok,
    Liste,
    Goruntu,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Karar {
    Sor(&'static str),
    Model { seviye: Seviye, ekran: Ekran, neden: &'static str },
}

const KOLAY_EN_COK: usize = 7;

/// Tek basina guvenli ve tek adimlik fiiller (duzlestirilmis kokler).
const KOLAY_FIIL: &[&str] = &[
    "ac", "kapat", "kapa", "tikla", "bas", "sec", "kaydir", "git", "gid", "oynat", "durdur", "baslat", "buyut", "kucult",
    "goster", "gec", "don", "ara", "yaz", "cal", "isaretle", "yenile", "duraklat", "atla", "sustur",
];
/// Hep guclu modele giden fiiller.
const ZOR_FIIL: &[&str] = &[
    "sil", "gonder", "at", "ode", "al", "indir", "yukle", "kur", "kaldir", "tasi", "kopyala", "yapistir", "paylas",
    "duzenle", "duzelt", "degistir", "hazirla", "olustur", "ozetle", "cevir", "karsilastir", "hesapla", "arastir", "bul",
    "oku", "acikla", "anlat", "ekle", "cikar", "doldur", "kaydet", "topla", "sirala", "planla", "kontrol", "incele",
    "cevapla", "yanitla", "ayarla", "bak", "soyle", "listele", "cek", "yap", "hallet", "coz", "bitir", "birak", "koy",
];
/// Nesnesi olmadan ne yapilacagi belli olmayan fiiller.
const NESNE_ISTER: &[&str] = &[
    "yap", "hallet", "duzelt", "degistir", "sil", "gonder", "at", "ac", "kapat", "kapa", "tikla", "bas", "sec", "yaz",
    "tasi", "ekle", "cikar", "kaldir", "ayarla", "coz", "bitir", "koy", "al", "kur", "duzenle", "paylas", "bul", "ara",
    "baslat", "goster", "indir", "yukle", "hazirla", "birak", "cek", "git", "gid", "gec",
];
const EK: &[&str] = &[
    "", "in", "iniz", "un", "sana", "sene", "ar", "er", "ir", "ur", "r", "iver", "uver", "iversene", "uversene", "yiver", "abilir", "ebilir", "yabilir",
    "yebilir", "yin",
];
const DOLGU: &[&str] = &[
    "bana", "benim", "icin", "lutfen", "hadi", "haydi", "bi", "bir", "su", "bu", "o", "sunu", "bunu", "onu", "sunlari", "bunlari",
    "onlari", "sey", "seyi", "seyler", "seyleri", "misin", "musun", "misiniz", "musunuz", "mi", "mu", "ya", "da", "de", "artik",
    "hemen", "simdi", "iste", "oradaki", "buradaki", "surdaki", "ordaki", "burdaki", "oraya", "buraya", "suraya", "sana", "ben",
    "sen", "tamam", "e", "abi", "kanka", "ajan", "orayi", "burayi", "surayi", "ondan", "bundan", "sundan", "ona", "buna", "suna",
    "isi", "islemi", "olani", "digerini", "oburunu", "ayni", "aynisini", "gibi", "oyle", "boyle", "soyle", "biraz", "zahmet", "zahmetse", "olmazsa", "rica", "etsem", "sadece", "musaitsen",
];
/// Fiile benzeyen adlar.
const AD: &[&str] = &["ayarlar", "yazar", "doner", "basin", "kurun", "alir"];
/// Bunlardan onceki sozcuk bir dugmenin adidir: "yenile tusuna bas".
const ETIKET: &[&str] = &[
    "tusu", "tusuna", "tusunu", "dugmesi", "dugmesine", "dugmesini", "butonu", "butonuna", "butonunu", "sekmesi", "sekmesine",
    "sekmesini", "menusu", "menusune", "menusunu", "secenegi", "secenegine", "secenegini", "yazisina", "yazan",
];
/// Yalniz kullanicinin bildigi sey: ekranda da modelde de karsiligi yok.
const ANI: &[&str] = &[
    "gecen", "gecenki", "dunku", "hani", "gecende", "zamanki", "zamankini", "birine", "birisine", "birilerine", "biryere", "biryerlere", "konustugumuz",
    "baktigimiz", "baktigim", "dedigim", "soyledigim", "bahsettigim", "malum", "bildigin",
];
/// Dugme adi bile olsa dikkat ister: "gonder tusuna bas".
const RISK: &[&str] = &["gonder", "onay", "satin", "siparis", "sepet", "odeme", "havale", "para", "iban", "sifre", "abone"];
const YON: &[&str] = &["ust", "alt", "yukari", "asagi", "son", "bas", "sag", "sol"];
const ISARET: &[&str] = &["bunu", "sunu", "onu", "bu", "su", "bunlari", "sunlari", "buradaki", "burdaki", "oradaki", "ordaki"];
const COK_ADIM: &[&str] = &[
    "ve", "sonra", "ardindan", "once", "eger", "her", "hepsi", "hepsini", "tum", "tumunu", "butun", "varsa", "yoksa",
    "olunca", "bitince", "ama", "fakat", "sirayla", "ayrica", "degilse",
];
const URETIM: &[&str] = &[
    "mail", "maili", "mailine", "eposta", "mektup", "dilekce", "rapor", "ozet", "ozeti", "hakkinda", "konulu", "siir", "kod", "kodu",
    "odev", "odevi", "sunum", "plan", "liste", "tablo", "cevap", "yanit", "mesaj", "mesaji", "uygun", "guzel", "kibar",
    "gore", "farki", "gereksiz", "gereksizleri", "fazla", "eski", "bazi",
];
const SORU: &[&str] = &[
    "ne", "nedir", "neden", "niye", "nasil", "kim", "kimdir", "kac", "hangi", "hangisi", "nerede", "nerde", "neresi", "kacta",
    "zaman", "demek", "var", "oldu", "ni",
];
const GORSEL: &[&str] = &[
    "resim", "resmi", "resimde", "resimdeki", "foto", "fotograf", "fotografi", "fotografta", "fotograftaki", "gorsel", "gorseli", "gorselde",
    "video", "videoda", "renk", "rengi", "renkli", "kirmizi", "mavi", "yesil", "sari", "harita", "haritada", "grafik", "grafigi",
    "grafikte", "cizim", "cizimi", "cizimde", "tuval", "sekil", "simge", "ikon", "ikona", "logo", "logosu", "gorunuyor",
];
const EKRANDA: &[&str] = &[
    "ekran", "ekrandaki", "ekranda", "ekrani", "sayfa", "sayfadaki", "sayfayi", "sayfada", "pencere", "penceredeki", "dugme", "buton",
    "sekme", "secili", "yazi", "yaziyi", "metni", "metin", "hata", "hatayi", "dosya", "dosyayi",
];

fn fiil(t: &str, kokler: &[&str]) -> bool {
    !AD.contains(&t) && kokler.iter().any(|k| t.strip_prefix(k).is_some_and(|ek| EK.contains(&ek)))
}
/// "acip", "kapatinca", "actiktan": ikinci bir is gelecek.
fn baglac_eki(t: &str) -> bool {
    KOLAY_FIIL.iter().chain(ZOR_FIIL).any(|k| {
        t.strip_prefix(k).is_some_and(|ek| {
            ["ip", "up", "yip", "inca", "ince", "unca", "unce", "yinca", "yince", "tiktan", "dikten", "dikdan", "tikten", "diktan", "arak", "erek", "yarak"]
                .contains(&ek)
        })
    })
}
fn var(t: &[&str], l: &[&str]) -> bool {
    t.iter().any(|x| l.contains(x))
}

/// Tirnak icindeki metin yazilacak veridir; kararda tek sozcuk sayilir.
fn tirnaksiz(s: &str) -> String {
    let mut cikti = String::new();
    let mut kalan = s;
    while let Some(b) = kalan.find(['"', '“', '«']) {
        let ac = kalan[b..].chars().next().unwrap_or('"');
        let kapat = match ac {
            '“' => '”',
            '«' => '»',
            _ => '"',
        };
        let ic = &kalan[b + ac.len_utf8()..];
        let Some(son) = ic.find(kapat) else { break };
        cikti.push_str(&kalan[..b]);
        cikti.push_str(" tirnakli ");
        kalan = &ic[son + kapat.len_utf8()..];
    }
    cikti + kalan
}

pub fn karar_ver(metin: &str) -> Karar {
    let duz = fold(&tirnaksiz(metin)).replace(['\'', '’'], " ' ");
    // "Chrome'u": kesmeden sonraki ek sozcuk sayilmaz.
    let mut ek = false;
    let t: Vec<&str> = duz
        .split(|c: char| c.is_whitespace() || (c.is_ascii_punctuation() && c != '\'') || c == '…')
        .filter(|x| !x.is_empty())
        .filter(|x| {
            let at = std::mem::replace(&mut ek, *x == "'");
            !at && *x != "'"
        })
        .collect();
    let anlamli: Vec<&str> = t.iter().copied().filter(|x| !DOLGU.contains(x)).collect();
    // Dugme adi olan sozcuk eylem sayilmaz.
    let eylem: Vec<&str> = anlamli
        .iter()
        .enumerate()
        .filter(|(i, _)| !anlamli.get(i + 1).is_some_and(|x| ETIKET.contains(x)))
        .map(|(_, x)| *x)
        .collect();
    let soru = metin.trim_end().ends_with('?') && !t.iter().any(|x| x.starts_with("misin") || x.starts_with("musun"))
        || var(&t, SORU);
    let fiiller = eylem.iter().filter(|x| fiil(x, KOLAY_FIIL) || fiil(x, ZOR_FIIL)).count();

    if anlamli.is_empty() {
        return Karar::Sor("Ne yapmamı istediğini biraz açar mısın?");
    }
    if !soru {
        if eylem.len() == anlamli.len() && anlamli.iter().all(|x| fiil(x, NESNE_ISTER)) {
            return Karar::Sor("Neyi kastettiğini söyler misin?");
        }
        let bir_yere = t.windows(2).any(|w| w[0] == "bir" && w[1].starts_with("yer"));
        if fiiller > 0 && (var(&t, ANI) || bir_yere) {
            return Karar::Sor("Hangisini kastettiğini söyler misin?");
        }
        if fiiller == 0 && anlamli.len() <= 2 && !anlamli.iter().any(|x| baglac_eki(x)) {
            return Karar::Sor("Bununla ne yapmamı istersin?");
        }
    }

    let gorsel = var(&t, GORSEL)
        || (var(&t, EKRANDA) && (soru || var(&t, &["ozetle", "acikla", "anlat", "oku", "goster", "bak"])));
    let ekranda = var(&t, EKRANDA) || var(&t, ISARET);
    let ekran = if gorsel {
        Ekran::Goruntu
    } else if soru && !ekranda && fiiller == 0 {
        Ekran::Yok
    } else {
        Ekran::Liste
    };
    let zor = |neden| Karar::Model { seviye: Seviye::Zor, ekran, neden };

    if soru {
        return zor("soru");
    }
    if var(&t, COK_ADIM) || eylem.iter().any(|x| baglac_eki(x)) || fiiller > 1 {
        return zor("çok adım");
    }
    if eylem.iter().any(|x| fiil(x, ZOR_FIIL)) {
        return zor("dikkat isteyen iş");
    }
    if t.iter().any(|x| RISK.iter().any(|r| x.starts_with(r)) || *x == "sil" || *x == "ode") {
        return zor("riskli iş");
    }
    // "ahmete yaz": ne yazilacagi belli degil.
    if anlamli.len() <= 2 && eylem.iter().any(|x| fiil(x, &["yaz"])) {
        return zor("içerik");
    }
    // "en alttaki" yer bildirir, "en ucuz" karsilastirma ister.
    if t.windows(2).any(|w| w[0] == "en" && !YON.iter().any(|y| w[1].starts_with(y))) {
        return zor("karşılaştırma");
    }
    if var(&t, URETIM) {
        return zor("içerik");
    }
    if fiiller == 0 {
        return zor("tanınmayan iş");
    }
    if anlamli.len() > KOLAY_EN_COK {
        return zor("uzun istek");
    }
    Karar::Model { seviye: Seviye::Kolay, ekran, neden: "tek açık adım" }
}

/// Hizli modelin gidisi; yanlislikla kolay sayilan is guclu modele buradan devredilir.
#[derive(Debug, Clone, Copy, Default)]
pub struct Gidis {
    pub adim: u32,
    pub hata: u32,
}
impl Gidis {
    pub fn devret(&self) -> Option<&'static str> {
        match self {
            g if g.hata >= 2 => Some("iki hata"),
            g if g.adim >= 10 => Some("çok adım sürdü"),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests;
