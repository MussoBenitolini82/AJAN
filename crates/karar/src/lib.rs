//! Aninda taninmayan komut icin karar: hangi model, ekranin nesi, yoksa once soru mu.
//! Gunluk masaustu isi hizli modele, uretim/analiz, riskli ve belirsiz is guclu modele gider.
//! Yazdirilan metin (dikte) karara katilmaz; uzunluk tek basina olcut degildir.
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
    /// `?` ile bitmiyorsa soru degil, hazir cevaptir; cagiran cevap beklemez.
    Sor(&'static str),
    Model { seviye: Seviye, ekran: Ekran, neden: &'static str },
}

/// Bundan cok gunluk adim iceren cumle artik basit bir zincir degildir.
const EN_COK_ADIM: usize = 4;
/// Fiili taninmayan istek bu kadar anlamli sozcuge dek kisa sayilir.
const KISA_IS: usize = 4;
/// Kisa da olsa geri donusu zor isler guclu modelde kalir.
const AGIR: &[&str] = &["temizle", "format", "bicimlendir", "sifirla", "iptal", "bosalt", "sonlandir", "kaldir", "yok", "imha", "gerial"];

/// Gunluk masaustu fiilleri (duzlestirilmis kokler).
const KOLAY_FIIL: &[&str] = &[
    "ac", "kapat", "kapa", "tikla", "bas", "sec", "kaydir", "git", "gid", "oynat", "durdur", "baslat", "buyut", "kucult",
    "goster", "gec", "don", "ara", "yaz", "cal", "isaretle", "yenile", "duraklat", "atla", "sustur", "gir", "gonder",
    "yolla", "kopyala", "yapistir", "kaydet",
];
/// Yalniz "bununla ne yapayim?" sorusunu onler: fiil bellidir, zorlugunu sozcuk sayisi ve `AGIR` belirler.
const DIGER_FIIL: &[&str] = &[
    "oyna", "kis", "artir", "arttir", "azalt", "yukselt", "dusur", "indir", "uyut", "uyandir", "kilitle", "temizle", "bosalt", "guncelle",
    "tara", "kirp", "dondur", "ciz", "boya", "dinle", "izle", "calistir", "sar", "yazdir", "bagla", "birlestir", "bol", "ayir", "onayla",
    "reddet", "dene", "ogren", "ogret", "hatirla", "hatirlat", "tekrarla", "kes", "say", "yakinlastir",
    "uzaklastir", "cik", "begen", "hizlandir", "yavaslat", "acilsin", "kapansin", "calsin", "dursun", "formatla", "sifirla", "sonlandir",
];
/// Hep guclu modele giden fiiller. "at" ve "bul" icin `yeri_belli`ye de bakilir.
const ZOR_FIIL: &[&str] = &[
    "sil", "at", "ode", "al", "indir", "yukle", "kur", "kaldir", "tasi", "paylas",
    "duzenle", "duzelt", "degistir", "hazirla", "olustur", "ozetle", "cevir", "karsilastir", "hesapla", "arastir", "bul",
    "oku", "acikla", "anlat", "ekle", "cikar", "doldur", "topla", "sirala", "planla", "kontrol", "incele",
    "cevapla", "yanitla", "ayarla", "bak", "soyle", "listele", "cek", "yap", "hallet", "coz", "bitir", "birak", "koy",
];
/// Yazdirilan metnin icinde gecerse metni modelin uretmesi beklenir: "listeyi ozetleyip yaz".
const URETIM_FIIL: &[&str] = &[
    "ozetle", "cevir", "karsilastir", "hesapla", "arastir", "oku", "bul", "hazirla", "olustur", "duzelt", "topla", "sirala",
    "listele", "incele", "bak",
];
/// Nesnesi olmadan ne yapilacagi belli olmayan fiiller.
const NESNE_ISTER: &[&str] = &[
    "yap", "hallet", "duzelt", "degistir", "sil", "gonder", "at", "ac", "kapat", "kapa", "tikla", "bas", "sec", "yaz",
    "tasi", "ekle", "cikar", "kaldir", "ayarla", "coz", "bitir", "koy", "al", "kur", "duzenle", "paylas", "bul", "ara",
    "baslat", "goster", "indir", "yukle", "hazirla", "birak", "cek", "git", "gid", "gec",
];
const EK: &[&str] = &[
    "", "in", "iniz", "un", "sana", "sene", "ar", "er", "ir", "ur", "r", "iver", "uver", "iversene", "uversene", "yiver", "abilir", "ebilir", "yabilir",
    "yebilir", "alim", "elim", "yalim", "yelim", "san", "sen", "yin", "ip", "up", "yip", "yup",
];
const DOLGU: &[&str] = &[
    "bana", "benim", "icin", "lutfen", "hadi", "haydi", "bi", "bir", "su", "bu", "o", "sunu", "bunu", "onu", "sunlari", "bunlari",
    "onlari", "sey", "seyi", "seyler", "seyleri", "misin", "musun", "misiniz", "musunuz", "mi", "mu", "ya", "da", "de", "artik",
    "hemen", "simdi", "iste", "oradaki", "buradaki", "surdaki", "ordaki", "burdaki", "oraya", "buraya", "suraya", "sana", "ben",
    "sen", "tamam", "e", "abi", "kanka", "ajan", "orayi", "burayi", "surayi", "ondan", "bundan", "sundan", "ona", "buna", "suna",
    "isi", "islemi", "olani", "digerini", "oburunu", "ayni", "aynisini", "gibi", "oyle", "boyle", "soyle", "biraz", "zahmet", "zahmetse", "olmazsa", "rica", "etsem", "bakalim", "sadece", "musaitsen",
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
/// Dugme adi ya da mesajin parcasi bile olsa dikkat ister: "500 lira para gonder".
const RISK: &[&str] = &["onay", "satin", "siparis", "sepet", "odeme", "havale", "para", "iban", "sifre", "abone", "lira", "tl", "dolar", "euro", "kredi", "cvv"];
const YON: &[&str] = &["ust", "alt", "yukari", "asagi", "son", "bas", "sag", "sol"];
const ISARET: &[&str] = &["bunu", "sunu", "onu", "bu", "su", "bunlari", "sunlari", "buradaki", "burdaki", "oradaki", "ordaki"];
/// Kosul ya da "hepsini tek tek": bakip karar vermek gerekir.
const KOSUL: &[&str] = &[
    "eger", "her", "hepsi", "hepsini", "tum", "tumunu", "butun", "varsa", "yoksa", "olunca", "bitince", "sirayla", "degilse",
];
/// Bir seyi secmek ya da tartmak gerekir.
const YARGI: &[&str] = &[
    "uygun", "guzel", "kibar", "gore", "farki", "gereksiz", "gereksizleri", "fazla", "eski", "bazi", "konulu",
];
/// "yaz" ile gelirse metni model uretecek demektir.
const URETIM: &[&str] = &[
    "mail", "maili", "mailine", "eposta", "mektup", "dilekce", "rapor", "ozet", "ozeti", "hakkinda", "siir", "kod", "kodu",
    "odev", "odevi", "sunum", "plan", "liste", "listesi", "tablo", "cevap", "yanit", "mesaj", "mesaji",
];
/// "WhatsApp'ta", "Google'da": bunlarla gelen "bul" ve "at" gunluk istir.
const YER: &[&str] = &[
    "whatsapp", "vatsap", "youtube", "yutub", "google", "spotify", "discord", "instagram", "gmail", "chrome", "opera", "edge",
];
const SORU: &[&str] = &[
    "ne", "nedir", "neden", "niye", "nasil", "kim", "kimdir", "kac", "hangi", "hangisi", "nerede", "nerde", "neresi", "kacta",
    "zaman", "demek", "var", "oldu", "ni", "neler", "neyi", "neyin", "neye", "nereye", "nereden", "nerden", "nereyi", "kimin", "kimi", "kimsin",
    "kaci", "kaca", "kacinci", "naber", "anlamadim",
];
/// Tek basina hicbir sey istemeyen, cogu kez yanlis duyulmus sesler (yinelenen harfleri teklenmis).
const BOS_SOZ: &[&str] = &["ne", "ha", "hi", "h", "hm", "e", "a", "o", "ah", "oh", "of", "ay", "hah", "efendim", "ajan", "hey", "alo"];
/// Olumsuzu "yapma" demek olan fiiller; "arama", "alma" gibi ad da olanlar yoktur.
const YAPMA: &[&str] = &[
    "ac", "kapat", "kapa", "durdur", "baslat", "sil", "gonder", "yolla", "yaz", "kis", "kilitle", "kaydet", "yenile", "tikla", "bas", "uyut",
    "oynat", "oyna", "yap", "git", "indir", "kaldir", "degistir", "tasi", "paylas", "buyut", "kucult", "dokun", "elle", "bitir", "birak",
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
/// "acinca", "actiktan": ikinci bir is gelecek. "acip" zaten fiil sayilir.
fn baglac_eki(t: &str) -> bool {
    KOLAY_FIIL.iter().chain(ZOR_FIIL).any(|k| {
        t.strip_prefix(k).is_some_and(|ek| {
            ["inca", "ince", "unca", "unce", "yinca", "yince", "tiktan", "dikten", "dikdan", "tikten", "diktan", "arak", "erek", "yarak"]
                .contains(&ek)
        })
    })
}
const BOS_CEVAP: &str = "Buradayım. Ne yapacağımı söyle, yapayım.";

/// "Ne?", "Hı?": istek de cevap da degildir.
pub fn bos_soz(metin: &str) -> bool {
    karar_ver(metin) == Karar::Sor(BOS_CEVAP)
}

/// Cevabi hep ayni olan soz: anlamsiz ses, selam ya da yalniz "X'i kapatma". Modele gitmez, cevabi soru degildir.
fn sabit_cevap(t: &[&str], anlamli: &[&str], fiiller: usize, kime: bool) -> Option<&'static str> {
    let tekli = |w: &str| {
        let mut o = String::new();
        w.chars().for_each(|c| if !o.ends_with(c) { o.push(c) });
        o
    };
    if (1..=3).contains(&t.len()) && t.iter().all(|w| BOS_SOZ.contains(&tekli(w).as_str())) {
        // Yalin "o" ve "e" bir seyi gosteriyor olabilir.
        if !matches!(t, ["o" | "e" | "a"]) {
            return Some(BOS_CEVAP);
        }
    }
    // Sessizlikte ses taniminin uydurdugu video kapanislari.
    let cumle = t.join(" ");
    if t.len() <= 7 && ["altyazi m k", "altyazi mk", "abone olmayi unutma", "izlediginiz icin tesekkur"].iter().any(|u| cumle.starts_with(u)) {
        return Some(BOS_CEVAP);
    }
    let selam: Vec<&str> = t.iter().copied().filter(|w| !matches!(*w, "ajan" | "kanka" | "abi" | "cok" | "ya" | "sana" | "hey")).collect();
    match selam[..] {
        ["merhaba" | "merhabalar" | "selam" | "selamlar"] => return Some("Merhaba, seni dinliyorum."),
        ["gunaydin"] => return Some("Günaydın, seni dinliyorum."),
        ["iyi", "aksamlar" | "gunler"] => return Some("Sana da. Seni dinliyorum."),
        ["iyi", "geceler"] => return Some("İyi geceler."),
        ["tesekkurler" | "sagol" | "sagolasin" | "eyvallah"] | ["tesekkur", "ederim" | "ettim"] | ["sag", "ol" | "olasin"] => return Some("Rica ederim."),
        ["supersin" | "harikasin" | "aferin" | "bravo"] => return Some("Teşekkür ederim."),
        _ => {}
    }
    let anlamli = anlamli.strip_suffix(&["sakin"]).unwrap_or(anlamli);
    let (son, bas) = anlamli.split_last()?;
    // "youtube'u açmak istemiyorum"
    if *son == "istemiyorum" && bas.last().is_some_and(|w| ["mak", "mek", "mani", "meni"].iter().any(|e| w.ends_with(e))) {
        return Some("Tamam, yapmıyorum.");
    }
    let olumsuz = ["ma", "me", "mayin", "meyin", "masana", "mesene", "mayiver", "meyiver"]
        .iter()
        .any(|e| son.strip_suffix(e).is_some_and(|k| YAPMA.contains(&k)));
    // Nesnesi belli olmayan "dosya silme" bir isin adi da olabilir.
    let nesne = kime || bas.iter().any(|w| w.len() > 2 && w.ends_with(['i', 'u'])) || t.iter().any(|w| matches!(*w, "sakin" | "hicbir")) || bas.is_empty();
    // Zamani soylenmis ya da beklenen bir is varsa "yapmıyorum" demek yaniltir; onu iptal etmek ayri istir.
    let zamanli = t.iter().any(|w| {
        w.starts_with(|c: char| c.is_ascii_digit())
            || ["ince", "inca", "unca", "unce"].iter().any(|e| w.ends_with(e))
            || matches!(*w, "yarin" | "bugun" | "aksam" | "sabah" | "gece")
    });
    if zamanli {
        return None;
    }
    if olumsuz && fiiller == 0 && t.iter().any(|w| w.starts_with("bilgisayar")) {
        return Some("Şu an yapmıyorum. Kurulmuş bir bekleme ya da zamanlanmış iş varsa /bekle iptal veya /zamanla ile kaldırabilirsin.");
    }
    (olumsuz && nesne && fiiller == 0 && bas.len() <= 5 && !var(t, &["ama", "fakat", "ve", "sonra", "yerine", "her"])).then_some("Tamam, yapmıyorum.")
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

const YAZDIR: &[&str] = &["yaz", "gonder", "yolla", "yapistir"];

/// Noktalama ve kesme eki atilmis tek sozcuk.
fn sade(w: &str) -> String {
    let f = fold(w).replace('’', "'");
    f.trim_matches(|c: char| c.is_ascii_punctuation() || c == '…').split('\'').next().unwrap_or_default().to_string()
}

/// "Ahmet'e", "Defteri'ne"
fn ekli(w: &str) -> bool {
    w.replace('’', "'").split_once('\'').is_some_and(|(_, e)| matches!(fold(e).as_str(), "e" | "a" | "ye" | "ya" | "ne" | "na"))
}

/// "Chrome'u", "Spotify'ı"
fn belirtme(w: &str) -> bool {
    w.replace('’', "'").split_once('\'').is_some_and(|(_, e)| matches!(fold(e).as_str(), "i" | "u" | "yi" | "yu" | "ni" | "nu"))
}

/// Metni aynen verilmis istekte metnin yerine tek sozcuk koyar: "şunu yaz: ...", "yaz ki ...", "... diye yaz".
fn diktesiz(metin: &str) -> Option<String> {
    let v: Vec<&str> = metin.split_whitespace().collect();
    let s: Vec<String> = v.iter().map(|w| sade(w)).collect();
    let yazdir = |w: &str| fiil(w, YAZDIR);
    for i in 0..v.len().saturating_sub(1) {
        let iki_nokta = v[i].ends_with(':') && (yazdir(&s[i]) || i > 0 && yazdir(&s[i - 1]));
        let ki = s[i + 1] == "ki" && (yazdir(&s[i]) || s[i] == "de") && i + 2 < v.len();
        let sunu = i > 0 && yazdir(&s[i]) && matches!(s[i - 1].as_str(), "sunu" | "sunlari");
        if iki_nokta || ki || sunu {
            // "sunu" metnin kendisidir; geride kalirsa eksik nesne sanilir.
            let bas: Vec<&str> = v[..=i].iter().zip(&s).filter(|(_, x)| *x != "sunu").map(|(w, _)| *w).collect();
            return Some(format!("{} tirnakli", bas.join(" ").trim_end_matches(':')));
        }
        if s[i] == "diye" && i > 0 && s[i + 1..].iter().take(3).any(|x| yazdir(x) || fiil(x, &["at"])) {
            // Alicidan onceki sozcukler ve "silip" gibi adimlar metin degil, istir.
            let alici = v[..i].iter().take(5).rposition(|w| ekli(w)).map_or(0, |k| k + 1);
            let is = (0..i).filter(|k| *k < alici || ZOR_FIIL.iter().any(|z| uretip(&s[*k], z))).map(|k| v[k]);
            return Some(format!("{} tirnakli {}", is.collect::<Vec<_>>().join(" "), v[i..].join(" ")));
        }
    }
    None
}

/// "WhatsApp'ta Ahmet'e <metin> yaz": metnin sozcuk araligi. Alici ya da yer kesmeyle belli olmali.
fn ara_metin(v: &[&str]) -> Option<(usize, usize)> {
    let son = v.len().checked_sub(1)?;
    if !fiil(&sade(v[son]), YAZDIR) {
        return None;
    }
    let i = v.iter().take(5).take(son).rposition(|w| ekli(w))?;
    (i + 1 < son).then_some((i + 1, son))
}

pub fn karar_ver(metin: &str) -> Karar {
    let tirnaksiz = tirnaksiz(metin);
    let dikte = diktesiz(&tirnaksiz);
    let metin = dikte.as_deref().unwrap_or(&tirnaksiz);
    let ham: Vec<&str> = metin.split_whitespace().collect();
    // Metnin icindeki fiiller yapilacak is degildir; uretim ve risk sozcuklerine yine bakilir.
    let (disari, icerik) = match ara_metin(&ham).filter(|_| dikte.is_none()) {
        Some((a, b)) => (format!("{} tirnakli {}", ham[..a].join(" "), ham[b..].join(" ")), ham[a..b].join(" ")),
        None => (metin.to_string(), String::new()),
    };
    let icerik = fold(&icerik);
    let icerik: Vec<&str> = icerik.split(|c: char| !c.is_alphanumeric()).filter(|x| !x.is_empty()).collect();
    let yazdirilan = dikte.is_some() || !icerik.is_empty() || disari.contains(" tirnakli ");

    let duz = fold(&disari).replace(['\'', '’'], " ' ");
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
    // "yazar mısın" -> "yaz", "kapatabilir misin" -> "kapat"
    let mut t: Vec<&str> = t
        .into_iter()
        // "açarmısın" bitisik de yazilir.
        .flat_map(|x| match ["misin", "musun", "misiniz", "musunuz"].iter().find_map(|e| x.strip_suffix(e)).filter(|k| k.ends_with('r')) {
            Some(k) => vec![k, "misin"],
            None => vec![x],
        })
        .collect();
    for i in 1..t.len() {
        if t[i].starts_with("misin") || t[i].starts_with("musun") {
            let w = t[i - 1];
            let kok = || ["yabilir", "yebilir", "abilir", "ebilir", "ar", "er", "ir", "ur", "r"].iter().filter_map(|e| w.strip_suffix(e)).filter(|k| k.len() > 1);
            // "oynar": "oyn" degil "oyna".
            let bilinen = |k: &&str| [KOLAY_FIIL, ZOR_FIIL, DIGER_FIIL].iter().any(|l| l.contains(k));
            t[i - 1] = kok().find(bilinen).or_else(|| kok().next()).unwrap_or(w);
        }
    }
    // "Tamam'a bas": dugmenin adi dolgu degildir.
    let dugme = |i: usize| t[i] == "tamam" && t.get(i + 1).is_some_and(|x| matches!(*x, "bas" | "tikla"));
    let mut anlamli: Vec<&str> = t.iter().enumerate().filter(|(i, x)| !DOLGU.contains(x) || dugme(*i)).map(|(_, x)| *x).collect();
    // Sondaki "soyle" "şöyle" degil, fiildir.
    if !anlamli.is_empty() && t.last() == Some(&"soyle") {
        anlamli.push("soyle");
    }
    // Dugme adi olan sozcuk eylem sayilmaz.
    let eylem: Vec<&str> = anlamli
        .iter()
        .enumerate()
        .filter(|(i, _)| !anlamli.get(i + 1).is_some_and(|x| ETIKET.contains(x)))
        .map(|(_, x)| *x)
        .collect();
    let soru = disari.trim_end().ends_with('?') && !t.iter().any(|x| x.starts_with("misin") || x.starts_with("musun"))
        || var(&t, SORU)
        || t.len() > 1 && t.last().is_some_and(|x| matches!(*x, "mi" | "mu" | "midir" | "mudur" | "miydi" | "muydu"));
    let fiiller = eylem.iter().filter(|x| fiil(x, KOLAY_FIIL) || fiil(x, ZOR_FIIL)).count();

    if !yazdirilan {
        if let Some(c) = sabit_cevap(&t, &anlamli, fiiller, ham.iter().any(|w| ekli(w) || belirtme(w))) {
            return Karar::Sor(c);
        }
    }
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
        // "tetrisi oyna"
        let taninan = eylem.iter().any(|x| fiil(x, DIGER_FIIL));
        if fiiller == 0 && anlamli.len() <= 2 && !(taninan && anlamli.len() > 1) && !anlamli.iter().any(|x| baglac_eki(x)) {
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
    // "mesaj at", "YouTube'da bul" gunluk istir; "dosyalari at", "hatayi bul" degil.
    let yer = t.iter().any(|x| YER.iter().any(|y| x.starts_with(y)));
    let yeri_belli = |x: &str| {
        fiil(x, &["at"]) && (yazdirilan || yer || t.iter().any(|y| y.starts_with("mesaj") || *y == "selam"))
            || fiil(x, &["bul"]) && (yer || fiiller > 1)
    };
    if eylem.iter().any(|x| fiil(x, ZOR_FIIL) && !fiil(x, KOLAY_FIIL) && !yeri_belli(x)) {
        return zor("dikkat isteyen iş");
    }
    let kart = t.windows(2).any(|w| w[0] == "kart" && w[1].starts_with("numara"));
    let agir = t.iter().any(|x| AGIR.iter().any(|a| x.starts_with(a)));
    if fiiller > 0 && agir && !t.iter().any(|x| x.starts_with("iptal") || x.starts_with("yok")) || kart || t.iter().chain(&icerik).any(|x| RISK.iter().any(|r| x.starts_with(r))) || var(&t, &["sil", "ode"]) {
        return zor("riskli iş");
    }
    // Sekme ve pencerede "hepsi" tek kisayoldur.
    let pencere = t.iter().any(|x| x.starts_with("sekme") || x.starts_with("pencere"));
    if var(&t, KOSUL) && !pencere || fiiller > EN_COK_ADIM {
        return zor("çok adım");
    }
    if var(&icerik, URETIM) || var(&icerik, YARGI) || icerik.iter().any(|x| URETIM_FIIL.iter().any(|k| uretip(x, k))) {
        return zor("içerik");
    }
    let yaz = eylem.iter().any(|x| fiil(x, &["yaz"]));
    // "ahmete yaz": ne yazilacagi belli degil.
    if yaz && !yazdirilan && (anlamli.len() <= 2 || var(&t, URETIM)) {
        return zor("içerik");
    }
    // "en alttaki" yer bildirir, "en ucuz" karsilastirma ister.
    if var(&t, YARGI) || t.windows(2).any(|w| w[0] == "en" && !YON.iter().any(|y| w[1].starts_with(y))) {
        return zor("karşılaştırma");
    }
    if fiiller == 0 {
        // Kisa istek once hizli modelde denenir; yapamazsa guclu modele devreder.
        if anlamli.len() <= KISA_IS && ekran != Ekran::Goruntu && !agir {
            return Karar::Model { seviye: Seviye::Kolay, ekran, neden: "kısa iş" };
        }
        return zor("tanınmayan iş");
    }
    Karar::Model { seviye: Seviye::Kolay, ekran, neden: if fiiller > 1 { "günlük zincir" } else { "tek açık adım" } }
}

/// "ozetleyip", "bulup"
fn uretip(x: &str, kok: &str) -> bool {
    x.strip_prefix(kok).is_some_and(|ek| matches!(ek, "ip" | "up" | "yip" | "yup"))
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
            g if g.hata >= 3 => Some("üç hata"),
            g if g.adim >= 16 => Some("çok adım sürdü"),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests;
