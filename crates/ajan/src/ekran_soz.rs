//! Ekrana gore dinleme: soylenen komuttaki ad, ondeki pencerenin dugme, menu ve sekme adlariyla sesce karsilastirilir.
//! "skeçe tıkla" -> "Sketch'e tıkla". Cekirdegi (`coz`) saftir; emin olunmayan her durumda cumle oldugu gibi kalir.
use crate::okunus::sesler;
use guvenlik::fold;
use komut::{Parsed, Parser};
use ortak::{Action, Button, Desktop, Element, Elements, Mode, Risk, RiskContext};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq)]
pub enum Cozum {
    /// Cumleye dokunulmaz.
    Aynen,
    /// Okunusu ayni ya da neredeyse ayni: duzeltilmis cumle.
    Duzelt(String),
    /// Yakin ama kesin degil: once sorulur.
    Sor { aday: String, cumle: String },
}

/// Ekran okumasi bundan uzun surerse istek ozelliksiz surer.
const OKUMA_SURESI: Duration = Duration::from_millis(450);
const EN_COK_OGE: usize = 400;
const EN_UZUN_AD: usize = 40;
const EN_COK_SOZCUK: usize = 4;
/// Ikinci adaydan bu kadar iyi olmayan aday kesin sayilmaz.
const FARK: f32 = 0.07;
const AYNI_SES: f32 = 0.985;
/// Her uzunlukta sorulan, hicbirinde kesin sayilmayan puan.
const SORULAN: f32 = 0.879;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Hal {
    Yonelme,
    Belirtme,
}

/// Cumlenin ad disinda kalan parcalari ozgun yazimiyla.
#[derive(Debug, PartialEq)]
struct Bolum<'a> {
    bas: &'a str,
    ad: &'a str,
    /// "aracını seç"
    kalan: &'a str,
    /// Ad ile fiil arasinda "düğmesine", "aracını" var: ad ek almamistir.
    turlu: bool,
    hal: Hal,
}

const DOLGU: &[&str] = &["ajan", "hey", "lutfen", "hadi", "haydi", "simdi", "hemen", "kanka", "tamam", "bir", "bi", "su", "sonra"];
const TUR: &[&str] = &[
    "dugmesine", "dugmesini", "butonuna", "butonunu", "tusuna", "sekmesine", "sekmesini", "menusune", "menusunu", "aracina", "aracini",
    "simgesine", "simgesini", "ikonuna", "ikonunu", "secenegine", "secenegini", "komutuna", "komutunu", "kutusuna", "kutusunu", "ogesine", "ogesini",
    "linkine", "baglantisina", "bolumune", "bolumunu", "paneline", "panelini",
];
/// Bu sozcuklerden biri adin icindeyse cumle ad + fiil degildir: soru, mesaj, isaret ya da birkac is.
const AD_DISI: &[&str] = &[
    "ve", "ile", "icin", "gibi", "diye", "eger", "ama", "veya", "ya", "ne", "neyi", "neden", "nasil", "nerede", "nereye", "kim", "kimin", "hangi",
    "hangisini", "kac", "mi", "mu", "yaz", "yazip", "gonder", "gonderip", "soyle", "de", "da", "dedi", "dedim", "acip", "gidip", "girip", "basip", "tiklayip", "secip",
    "kapatip", "bulup", "bunu", "sunu", "onu", "buna", "suna", "ona", "bunun", "onun", "buraya", "oraya", "suraya", "burayi", "orayi", "bana", "sana", "bize",
    "beni", "seni", "benim", "senin", "mesaj", "mesaji", "mesajini", "mesajina", "ilk", "ikinci", "ucuncu", "sonuncu", "her", "hepsini", "tum", "butun", "sesli",
];

/// Yalniz "<ad> [türü] <fiil>" bicimindeki kisa emir. Uzun cumle, soru, iki isli cumle None.
fn bol(metin: &str) -> Option<Bolum<'_>> {
    let m = metin.trim();
    let kibar = |s: &str| matches!(s, "tiklar" | "basar" | "gecer" | "girer" | "acar" | "secer" | "baslatir" | "kullanir");
    let m = m.trim_end_matches(['.', '!', '?', ',', ' ']);
    if m.chars().count() > 80 || m.starts_with('/') || m.contains(|c: char| c.is_control() || ":;,\"“”?!()/\\".contains(c)) {
        return None;
    }
    let yer = |w: &str| w.as_ptr() as usize - m.as_ptr() as usize;
    let mut v: Vec<(&str, String)> = m.split_whitespace().map(|w| (w, fold(w).trim_end_matches('.').to_string())).collect();
    if v.last()?.1 == "lutfen" {
        v.pop();
    }
    let kibarca = v.len() > 2 && matches!(v[v.len() - 1].1.as_str(), "misin" | "musun") && kibar(&v[v.len() - 2].1);
    if metin.trim_end().ends_with('?') && !kibarca {
        return None;
    }
    let fiil = v.len().checked_sub(if kibarca { 2 } else { 1 })?;
    let hal = match v[fiil].1.as_str() {
        "tikla" | "tiklasana" | "tiklar" | "bas" | "bassana" | "basar" | "gec" | "gecsene" | "gecer" | "gir" | "girer" => Hal::Yonelme,
        "ac" | "acsana" | "acar" | "sec" | "secsene" | "secer" | "baslat" | "baslatir" | "kullan" | "kullanir" => Hal::Belirtme,
        _ => return None,
    };
    // "çift tıkla", "sağ tıkla"
    let mut son = fiil;
    if hal == Hal::Yonelme && v.get(son.wrapping_sub(1)).is_some_and(|w| matches!(w.1.as_str(), "cift" | "sag")) {
        son -= 1;
    }
    let bas = v[..son].iter().take_while(|w| DOLGU.contains(&w.1.as_str())).count();
    let turlu = son > bas + 1 && TUR.contains(&v[son - 1].1.as_str());
    let ad_son = son - turlu as usize;
    let ad = v.get(bas..ad_son).filter(|a| (1..=EN_COK_SOZCUK).contains(&a.len()))?;
    let kesmeli = |w: &str| w.contains(['\'', '’', '‘', '`', '´']);
    if ad.iter().any(|w| AD_DISI.contains(&w.1.as_str())) || ad[..ad.len() - 1].iter().any(|w| kesmeli(w.0)) || (turlu && kesmeli(ad[ad.len() - 1].0)) {
        return None;
    }
    let (ilk, sonu) = (yer(ad[0].0), yer(ad[ad.len() - 1].0) + ad[ad.len() - 1].0.len());
    Some(Bolum { bas: &m[..ilk], ad: &m[ilk..sonu], kalan: m[sonu..].trim_start(), turlu, hal })
}

/// Baska ozelligin zaten tanidigi cumle ekrana gore degistirilmez.
fn bilinen(metin: &str) -> bool {
    let ayristi = match Parser::new().parse(metin, 0) {
        Parsed::NotInstant | Parsed::ClickNamed(_) => false,
        // Ayristirici her "X aç" sozunu uygulama sayar; bozuk duyulan ad da buraya duser.
        Parsed::Actions(a) => !matches!(a[..], [Action::OpenApp { .. }]),
        _ => true,
    };
    ayristi
        || crate::aninda::sinifla(metin).is_some()
        || crate::zamanla::cumle(metin).is_some()
        || crate::dogal::komut(metin).is_some()
        || crate::mesaj::coz(metin).is_some()
        || crate::hazir::coz(metin).is_some()
        || crate::pencere_duzen::coz(metin).is_some()
}

/// Ekran okunmadan once bakilir: cogu cumlede ekrana hic bakilmaz.
pub fn olabilir(metin: &str) -> bool {
    // Uc sesten kisa adlar coz() tarafindan zaten elenir. UIA'yi hic cagirma.
    bol(metin).is_some_and(|b| !uygulama_adi(b.ad) && sesler(&sozcukler(b.ad).join(" ")).len() >= 3) && !bilinen(metin)
}

/// "Discord'a geç": bilinen uygulama adi, bozuk duyulmus bir dugme degildir.
fn uygulama_adi(ad: &str) -> bool {
    let f = fold(ad).replace(['’', '‘', '`', '´'], "'");
    let s: Vec<&str> = f.split_whitespace().collect();
    crate::aninda::uygulama_basi(&s).is_some_and(|(_, _, n)| n == s.len())
}

/// Ekrandaki ad komuta girebilecek kadar kisa ve duzse sade hali: kisayol ve uc nokta atilir.
/// Isaretli, cok satirli ya da uzun ad (sayfa metni olabilir) hic aday olmaz.
fn ad_temizle(ham: &str) -> Option<String> {
    if ham.contains(|c: char| c.is_control() && c != '\t') {
        return None;
    }
    let ad = ham.split(['\t', '(']).next()?.trim().trim_end_matches(['.', '…', ':', ' ']);
    let ad = ad.replace('&', if ad.contains(" & ") { "&" } else { "" });
    // "Dosya Alt+D"
    let ad = match ad.rsplit_once(' ') {
        Some((k, t)) if t.contains('+') && fold(t).starts_with(['c', 'a', 's']) => k.trim(),
        _ => ad.trim(),
    };
    let duz = ad.chars().all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '&')) && ad.starts_with(char::is_alphanumeric);
    let harf = ad.chars().filter(|c| c.is_alphabetic()).count();
    (duz && harf >= 2 && ad.chars().count() <= EN_UZUN_AD && ad.split_whitespace().count() <= EN_COK_SOZCUK).then(|| ad.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// Geri donmeyen ya da disari giden isin dugmesi: tahminle secilmez, en fazla sorulur.
fn riskli(ad: &str) -> bool {
    const TAM: &[&str] = &["sil", "ode", "at", "ok", "yes", "evet", "tamam", "pay", "buy", "kur", "izin", "son", "report", "block"];
    const BAS: &[&str] = &[
        "gonder", "yolla", "paylas", "satin", "siparis", "sepet", "odeme", "onay", "cikis", "oturum", "kapat", "kaldir", "sifirla", "temizle", "bosalt",
        "bicimlendir", "format", "kabul", "iptal", "abone", "yayinla", "havale", "transfer", "yukle", "engelle", "bildir", "ayril", "bagis", "vazgec",
        "delet", "remove", "send", "submit", "purchase", "order", "checkout", "confirm", "approve", "accept", "agree", "allow", "sign", "logout", "log out",
        "exit", "quit", "reset", "clear", "erase", "discard", "close", "uninstall", "install", "upload", "publish", "post", "share", "subscribe", "leave",
        "unfriend", "donate", "restart", "shutdown",
    ];
    let f = fold(ad);
    if f.split([' ', '-']).any(|w| TAM.contains(&w) || BAS.iter().any(|b| w.starts_with(b))) || f.contains("log out") || f.contains("yeniden baslat") {
        return true;
    }
    let oge = Element {
        no: 1, role: "button".into(), name: ad.into(), value: None, rect: Default::default(), enabled: true, focused: false, password: false,
        hwnd: 0, runtime_id: vec![], acts: vec![],
    };
    let baglam = RiskContext { mode: Mode::Drive, window: None, element: Some(&oge), focused: None };
    guvenlik::assess(&Action::ClickElement { no: 1, button: Button::Left, count: 1 }, &baglam) != Risk::Allow
}

/// Turkce agizla okunusu yazimindan kuralla cikmayan yaygin Ingilizce arayuz sozcukleri.
const OKUNUS: &[(&str, &str)] = &[
    ("sketch", "skeç"), ("circle", "sörkıl"), ("view", "vyu"), ("new", "nyu"), ("move", "muv"), ("right", "rayt"), ("light", "layt"),
    ("dimension", "daymenşın"), ("evaluate", "ivalyueyt"), ("drawing", "droving"), ("draw", "dro"), ("extrude", "ekstrud"), ("extruded", "ekstrudıd"),
    ("cut", "kat"), ("search", "sörç"), ("design", "dizayn"), ("review", "rivyu"), ("preview", "privyu"), ("image", "imiç"), ("build", "bild"), ("rebuild", "ribild"),
    ("previous", "priviyıs"), ("library", "laybreri"), ("scene", "sin"), ("merge", "mörç"), ("timeline", "taymlayn"), ("table", "teybıl"),
    ("title", "taytıl"), ("surface", "sörfıs"), ("manager", "menecır"), ("queue", "kyu"), ("mute", "myut"), ("friends", "frends"),
    ("server", "sörvır"), ("find", "faynd"), ("undo", "andu"), ("redo", "ridu"), ("paste", "peyst"), ("open", "opın"), ("show", "şov"),
    ("window", "vindov"), ("width", "vidt"), ("height", "hayt"), ("weight", "veyt"), ("behind", "bihaynd"), ("write", "rayt"), ("insert", "insört"),
    ("convert", "konvört"), ("reverse", "rivörs"), ("dome", "dom"), ("type", "tayp"), ("live", "layv"), ("change", "çeync"), ("language", "lengviç"),
];
/// Ses taniminin gercek bir Turkce sozcuge cevirdigi okunuslar.
const DUYULUS: &[(&str, &str)] = &[("part", "fark")];

/// Ingilizce yazilmis sozcugun Turk agziyla kabaca okunusu.
fn ingilizce(w: &str) -> String {
    if let Some((_, o)) = OKUNUS.iter().find(|(a, _)| *a == w) {
        return o.to_string();
    }
    if let Some(k) = w.strip_suffix('s').filter(|k| k.len() > 2 && !k.ends_with(['s', 'u', 'i'])) {
        return ingilizce(k) + "s";
    }
    let unlu = |c: char| "aeiou".contains(c);
    let c: Vec<char> = w.chars().collect();
    // Sonu "e" ile biten tek unsuzlu hece: "line" -> layn, "save" -> seyv.
    let sihirli = match c[..] {
        [.., v, u, 'e'] if (unlu(v) || v == 'y') && !unlu(u) && u != 'w' && c.len() > 3 && !(c.len() > 4 && unlu(c[c.len() - 4])) => Some(c.len() - 3),
        _ => None,
    };
    let mut o = String::new();
    let mut i = 0;
    while i < c.len() {
        let kalan: String = c[i..].iter().collect();
        if sihirli == Some(i) {
            o.push_str(match c[i] {
                'a' => "ey",
                'i' | 'y' => "ay",
                'e' => "i",
                'o' => "o",
                _ => "u",
            });
            o.push_str(match c[i + 1] {
                'g' => "c",
                'c' => "s",
                'k' | 'q' => "k",
                _ => "",
            });
            if !matches!(c[i + 1], 'g' | 'c' | 'k' | 'q') {
                o.push(c[i + 1]);
            }
            break;
        }
        const SON: &[(&str, &str)] = &[("ation", "eyşın"), ("tion", "şın"), ("sion", "şın"), ("ture", "çır"), ("age", "ic"), ("er", "ır"), ("or", "ır"), ("ow", "o"), ("ey", "i"), ("y", "i")];
        if let Some((_, y)) = SON.iter().find(|(s, _)| kalan == *s && i > 1) {
            o.push_str(y);
            break;
        }
        if kalan == "le" && i > 1 && !unlu(c[i - 1]) {
            o.push_str("ıl");
            break;
        }
        if kalan == "e" && i > 2 {
            break;
        }
        const ORTA: &[(&str, &str)] = &[
            ("tch", "ç"), ("igh", "ay"), ("dge", "c"), ("ch", "ç"), ("sh", "ş"), ("ph", "f"), ("th", "t"), ("ck", "k"), ("qu", "kv"), ("ee", "i"), ("ea", "i"),
            ("oo", "u"), ("ou", "au"), ("ow", "av"), ("ai", "ey"), ("ay", "ey"), ("oa", "o"), ("au", "o"), ("aw", "o"), ("ew", "yu"), ("ce", "se"), ("ci", "si"), ("cy", "si"),
        ];
        if let Some((s, y)) = ORTA.iter().find(|(s, _)| kalan.starts_with(s)) {
            o.push_str(y);
            i += s.len();
            continue;
        }
        let kapali = c.get(i + 1).is_some_and(|x| !unlu(*x)) && c.get(i + 2).is_none_or(|x| !unlu(*x));
        o.push_str(match c[i] {
            'u' if kapali => "a",
            'c' => "k",
            'j' => "c",
            _ => "",
        });
        if !matches!(c[i], 'c' | 'j') && !(c[i] == 'u' && kapali) {
            o.push(c[i]);
        }
        i += 1;
    }
    o
}

/// `okunus::benzerlik`ten siki: orada aranan cumlenin tamami uygulama acma istegidir, burada her soz her dugmeye benzeyebilir.
/// 1: ayni okunus. Bastaki unsuz kumesine giren "ı/i" ("simart") ucuz, baska unlu ve unsuz farki pahalidir.
fn yakinlik(a: &[char], b: &[char]) -> f32 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let ek = |i: usize, c: char| match c {
        'i' if i < 3 => 0.5,
        'h' => 0.5,
        'a' | 'i' | 'o' => 0.9,
        _ => 1.0,
    };
    let degis = |x: char, y: char| {
        let unlu = |c: char| matches!(c, 'a' | 'i' | 'o');
        match (x.min(y), x.max(y)) {
            (x, y) if x == y => 0.0,
            ('a', 'i') | ('i', 'o') => 0.7,
            ('m', 'n') | ('f', 'p') | ('c', 's') => 0.7,
            _ if unlu(x) != unlu(y) => 1.6,
            _ => 1.0,
        }
    };
    // Tek satir: her ses icin yeniden bellek ayirma. Sol ust eski hucreyi sakla.
    let mut on = Vec::with_capacity(b.len() + 1);
    on.push(0.0_f32);
    for (j, y) in b.iter().enumerate() {
        on.push(on[j] + ek(j, *y));
    }
    for (i, x) in a.iter().enumerate() {
        let sil = ek(i, *x);
        let mut capraz = on[0];
        on[0] += sil;
        for (j, y) in b.iter().enumerate() {
            let ust = on[j + 1];
            on[j + 1] = (capraz + degis(*x, *y)).min(ust + sil).min(on[j] + ek(j, *y));
            capraz = ust;
        }
    }
    1.0 - on[b.len()] / a.len().max(b.len()) as f32
}

/// Adin denenecek okunuslari: yazildigi gibi, Ingilizce ve karisik. Turkce ekranda ("Kabuk", "Bul") kuralla okunus uydurulmaz.
fn okunuslar(ad: &str, turkce_ekran: bool) -> Vec<Vec<String>> {
    let turkce = turkce_harfli(ad);
    let sozcuk: Vec<Vec<String>> = fold(ad)
        .split([' ', '-', '&'])
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut v = vec![w.to_string()];
            let listede = OKUNUS.iter().chain(DUYULUS).any(|(a, _)| *a == w);
            if !turkce && w.len() > 2 && w.is_ascii() && (!turkce_ekran || listede) {
                v.push(ingilizce(w));
                v.extend(DUYULUS.iter().filter(|(a, _)| *a == w).map(|(_, o)| o.to_string()));
                v.dedup();
            }
            v
        })
        .collect();
    let mut hepsi: Vec<Vec<String>> = vec![vec![]];
    for s in &sozcuk {
        hepsi = hepsi.iter().flat_map(|o| s.iter().map(move |w| o.iter().cloned().chain([w.clone()]).collect())).collect();
    }
    hepsi.truncate(32);
    hepsi
}

/// Okunusu unluyle ya da unsuzle biten adin alabilecegi hal ekleri.
fn ekler(hal: Hal, turlu: bool, unlu_son: bool) -> &'static [&'static str] {
    match (turlu, hal, unlu_son) {
        (true, ..) => &[""],
        (_, Hal::Yonelme, true) => &["", "ya", "na"],
        (_, Hal::Yonelme, _) => &["", "a"],
        (_, Hal::Belirtme, true) => &["", "yi", "yu", "ni", "nu"],
        (_, Hal::Belirtme, _) => &["", "i", "u"],
    }
}

fn turkce_harfli(ad: &str) -> bool {
    ad.contains(|c: char| "çğıöşüÇĞİÖŞÜ".contains(c))
}

/// Anlami acik arayuz sozleri. Kullanici bunlardan birini soylediyse, o sozcugu tasimayan ad onun kastettigi sey degildir:
/// "önceki" yerine "Sonraki", "sol düzlem" yerine "Sağ Düzlem" secilmesin.
const ACIK_SOZ: &[&str] = &[
    "on", "arka", "ust", "alt", "sag", "sol", "orta", "yan", "onceki", "sonraki", "ileri", "geri", "ilk", "son", "yeni", "eski", "buyut", "kucult", "buyuk", "kucuk", "ac", "kapat", "ekle", "cikar",
    "baslat", "durdur", "evet", "hayir", "bir", "iki", "uc", "dort", "bes", "alti", "yedi", "sekiz", "dokuz", "yatay", "dikey", "acik", "koyu", "ic", "dis", "tek", "cift", "genis", "dar", "uzun", "kisa", "ince", "kalin", "egik",
    "front", "back", "bottom", "left", "right", "next", "previous", "undo", "redo", "start", "stop", "in", "out", "yinele", "kaydet", "dosya", "duzen", "duzenle", "gorunum", "arac", "araclar", "ayar", "ayarlar", "yardim",
    "pencere", "sekme", "resim", "metin", "yazi", "sayfa", "klasor", "video", "muzik", "sarki", "ses", "ekran", "menu", "sohbet", "ara", "bul", "yazdir", "kopyala", "yapistir",
    "kes", "sil", "paylas", "indir", "yukle", "yenile", "tablo", "grafik", "liste", "foto", "fotograf", "kamera", "takvim", "harita", "profil", "hesap", "kanal", "bildirim", "renk", "kirmizi", "mavi", "yesil", "sari", "siyah", "beyaz",
    "boyut", "kalem", "silgi", "cizgi", "daire", "cember", "dikdortgen", "yay", "delik", "duzlem", "eskiz", "olcu", "parca", "montaj", "kati", "yuzey", "kapi", "isik", "telefon", "oda", "oyun", "not", "notlar",
    "takim", "saat", "gun", "hava", "ders", "soru", "cevap", "kitap", "film", "dizi", "dil", "kart", "yol", "yer", "is", "su", "kapak", "baski", "bolum", "arama", "giris", "cikis", "arsiv", "kisi", "kisiler", "grup", "gruplar",
    "belge", "belgeler", "sunu", "slayt", "gecis", "animasyon", "sutun", "satir", "hucre", "formul", "veri", "filtre", "sirala", "test", "proje", "program", "uygulama", "oynat", "duraklat", "kuyruk", "sepet", "fiyat", "urun",
];
const EK: &[&str] = &[
    "a", "e", "i", "u", "ya", "ye", "yi", "yu", "na", "ne", "ni", "nu", "si", "su", "lar", "ler", "lari", "leri", "lara", "lere", "ini", "unu", "ina", "ine", "una", "une", "sini", "sunu", "sina", "sine", "suna", "sune", "larini", "lerini", "larina", "lerine",
    "da", "de", "ta", "te", "dan", "den", "in", "un", "nin", "nun", "im", "um", "imi", "umu",
];

/// "dosyayı" -> dosya: sozcuk koku ya da bilinen bir ekle uzamis hali mi? "kitabı" gibi yumusama da tanınır.
fn koku_mu(w: &str, kok: &str) -> bool {
    let ekli = |k: &str| w.strip_prefix(k).is_some_and(|e| e.is_empty() || EK.contains(&e));
    ekli(kok) || {
        let mut y = kok.to_string();
        let yumusak = match y.pop() {
            Some('p') => 'b',
            Some('k') => 'g',
            Some('t') => 'd',
            _ => return false,
        };
        y.push(yumusak);
        kok.len() > 2 && w.strip_prefix(y.as_str()).is_some_and(|e| !e.is_empty() && EK.contains(&e))
    }
}

fn sozcukler(ad: &str) -> Vec<String> {
    fold(ad).replace(['’', '‘', '`', '´'], "'").split([' ', '-', '&']).map(|w| w.replace('\'', "")).filter(|w| !w.is_empty()).collect()
}

/// Soylenen ad ekranda zaten oldugu gibi geciyor mu (son sozcukteki ek disinda)?
fn aynen_var(soylenen: &[String], ad: &[String]) -> bool {
    ad.windows(soylenen.len()).any(|w| {
        w.iter().zip(soylenen).enumerate().all(|(i, (a, s))| a == s || i + 1 == soylenen.len() && a.len() > 1 && s.strip_prefix(a.as_str()).is_some_and(|e| EK.contains(&e)))
    })
}

fn rakamlar(s: &str) -> String {
    s.chars().filter(char::is_ascii_digit).collect()
}

struct Aday<'a> {
    ad: &'a str,
    puan: f32,
    ilk_ses: bool,
    /// Uyan ek; bos: ek soylenmemis.
    ek: &'static str,
    /// Uyan okunusun sonu: "Line" unluyle yazilir ama "layn" diye biter.
    unlu_son: bool,
}

fn puanla<'a>(ad: &'a str, soz: &[String], sayilar: &str, duyulan: &[char], b: &Bolum, turkce_ekran: bool) -> Option<Aday<'a>> {
    let adin = sozcukler(ad);
    let yabanci = |a: &[String], b: &[String]| {
        a.iter().any(|w| ACIK_SOZ.iter().any(|k| koku_mu(w, k) && !b.iter().any(|x| koku_mu(x, k))))
    };
    if rakamlar(ad) != sayilar || yabanci(soz, &adin) {
        return None;
    }
    let mut en: Option<Aday> = None;
    for o in okunuslar(ad, turkce_ekran) {
        let unlu_son = o.last().is_some_and(|w| unlu_biter(w));
        let duyulus = o.iter().any(|w| DUYULUS.iter().any(|(_, d)| d == w));
        // "Biçim Boyacısı'nı", "Sıradaki'ne": "n" yalniz iyelikli ve -ki'li adda.
        let n_alir = o.len() > 1 || o.last().is_some_and(|w| w.ends_with("ki"));
        let kok = o.join(" ");
        for ek in ekler(b.hal, b.turlu, unlu_son).iter().filter(|e| n_alir || !e.starts_with('n')) {
            let s = sesler(&format!("{kok}{ek}"));
            let mut p = yakinlik(duyulan, &s);
            // Sozcukler bire bir karsiliksa hicbiri ilgisiz olamaz: "sol düzlem" ile "sağ düzlem".
            if o.len() > 1 && o.len() == soz.len() {
                let en_zayif = soz.iter().zip(&o).enumerate().map(|(i, (d, w))| {
                    let w = if i + 1 == o.len() { format!("{w}{ek}") } else { w.clone() };
                    yakinlik(&sesler(d), &sesler(&w))
                }).fold(1.0, f32::min);
                p = p.min(en_zayif + 0.2);
            }
            // Gercek bir sozcuk soylendi: kesin sayilmaz, sorulur.
            if duyulus {
                p = p.min(SORULAN);
            }
            // Eksiz hal once gelir: esitlikte ek uydurulmaz.
            if en.as_ref().is_none_or(|e| p > e.puan + 0.001) {
                en = Some(Aday { ad, puan: p, ilk_ses: s.first() == duyulan.first(), ek, unlu_son });
            }
        }
    }
    en
}

/// Duzeltilen adin alacagi ek: kullanicinin soyledigi unlu korunur ("layna geç" -> "Line'a geç").
fn ekle(a: &Aday, duyulan: &str, hal: Hal, turlu: bool) -> String {
    let ad = a.ad;
    // "asembliyi": kaynastirma ile ek okunusta tek sese iner, uyan ek bos gorunur.
    let son_ek = if hal == Hal::Yonelme { ["ya", "ye"] } else { ["yi", "yu"] };
    let gizli = a.unlu_son && son_ek.iter().any(|e| fold(duyulan).ends_with(e));
    let ekli = !a.ek.is_empty() || gizli;
    if turlu || !ekli && hal == Hal::Belirtme {
        return ad.to_string();
    }
    let kaynastir = if a.ek.starts_with('n') { "n" } else if a.unlu_son { "y" } else { "" };
    let son = duyulan.chars().rev().flat_map(char::to_lowercase).find(|c| c.is_alphabetic()).unwrap_or(' ');
    let uygun = if hal == Hal::Yonelme { "ae" } else { "ıiuü" };
    if ekli && uygun.contains(son) {
        return format!("{ad}'{kaynastir}{son}");
    }
    let f = ad.to_lowercase();
    let kalin = f.chars().rev().find(|c| "aeıioöuü".contains(*c)).is_some_and(|c| "aıou".contains(c));
    let e = match (hal, kalin) {
        (Hal::Yonelme, true) => "a",
        (Hal::Yonelme, false) => "e",
        (_, true) => "ı",
        _ => "i",
    };
    format!("{ad}'{kaynastir}{e}")
}

fn unlu_biter(s: &str) -> bool {
    // "assembly": sondaki y okunusta unludur.
    s.ends_with(|c| "aeıioöuü".contains(c)) || s.strip_suffix('y').is_some_and(|k| !k.ends_with(|c| "aeıioöuü".contains(c)))
}

/// Buyuk arac cubuklarinda iki parcayi ayni anda puanla. Eşit puanlarda
/// sirayi ve riskli ikinci adaylari koru. Is parcacigi acilamazsa seri devam et.
fn adaylar<'a>(adlar: &'a [String], puan: impl Fn(&'a str) -> Option<Aday<'a>> + Sync) -> Vec<Aday<'a>> {
    let hesapla = |parca: &'a [String]| parca.iter().filter_map(|a| puan(a)).collect::<Vec<_>>();
    if adlar.len() < 96 {
        return hesapla(adlar);
    }
    let (sol, sag) = adlar.split_at(adlar.len() / 2);
    std::thread::scope(|s| {
        let Ok(is) = std::thread::Builder::new().name("ekran-adlari".into()).spawn_scoped(s, || hesapla(sag)) else {
            return hesapla(adlar);
        };
        let mut sonuc = hesapla(sol);
        sonuc.extend(is.join().unwrap_or_else(|_| hesapla(sag)));
        sonuc
    })
}

/// Duyulan komuttaki adi ekrandaki adlarla esler. Saf: ekrana bakmaz, bir sey calistirmaz.
pub fn coz(metin: &str, adlar: &[String]) -> Cozum {
    let Some(b) = bol(metin).filter(|b| !uygulama_adi(b.ad) && !bilinen(metin)) else { return Cozum::Aynen };
    let soz = sozcukler(b.ad);
    let duyulan = sesler(&soz.join(" "));
    let n = duyulan.len();
    if n < 3 {
        return Cozum::Aynen;
    }
    let mut temiz = Vec::with_capacity(adlar.len());
    let mut gorulen = std::collections::HashSet::new();
    for ad in adlar.iter().filter_map(|a| ad_temizle(a)) {
        if aynen_var(&soz, &sozcukler(&ad)) {
            return Cozum::Aynen;
        }
        if gorulen.insert(fold(&ad)) {
            temiz.push(ad);
        }
    }
    let turkce_ekran = temiz.iter().filter(|a| turkce_harfli(a)).count() * 5 > temiz.len();
    let sayilar = rakamlar(&soz.concat());
    let puanlar = |a| puanla(a, &soz, &sayilar, &duyulan, &b, turkce_ekran);
    let mut en = adaylar(&temiz, puanlar);
    en.sort_by(|x, y| y.puan.total_cmp(&x.puan));
    let Some(ilk) = en.first() else { return Cozum::Aynen };
    // Kisa adda tek ses farki bile baska bir sozcuktur.
    let (dogrudan, sorulur) = match n {
        0..=4 => (AYNI_SES, 0.87),
        5..=9 => (0.88, 0.82),
        _ => (0.89, 0.8),
    };
    if ilk.puan < sorulur || (!ilk.ilk_ses && ilk.puan < 0.9) || (riskli(b.ad) && !riskli(ilk.ad)) {
        return Cozum::Aynen;
    }
    let yakin = en[1..].iter().filter(|a| ilk.puan - a.puan < if riskli(a.ad) { 2.0 * FARK } else { FARK }).count();
    // Ucten cok aday varsa soru da ise yaramaz.
    if yakin > 1 {
        return Cozum::Aynen;
    }
    let ad = ekle(ilk, b.ad, b.hal, b.turlu);
    let cumle = format!("{}{ad} {}", b.bas, b.kalan);
    // Ekrandaki ad cumleyi mesaja ceviremez.
    if crate::mesaj::coz(&cumle).is_some() {
        return Cozum::Aynen;
    }
    // Ajan'in kendi ozelligine donusen cumle (cizim disinda) tahminle baslamaz.
    let ozellik = || crate::dogal::komut(&cumle).is_some() && crate::solidworks::cumle(&cumle).is_none();
    let kesin = ilk.puan >= AYNI_SES || ilk.puan >= dogrudan && ilk.ilk_ses;
    if kesin && yakin == 0 && !riskli(ilk.ad) && !ozellik() {
        return Cozum::Duzelt(cumle);
    }
    Cozum::Sor { aday: ilk.ad.to_string(), cumle }
}

/// Ses ayari olcumu icin: yalniz sormadan yapilan duzeltme uygulanir.
#[allow(dead_code)] // `ses_ayar` baglar
pub fn duzelt(duyulan: &str, ekrandaki: &[String]) -> String {
    match coz(duyulan, ekrandaki) {
        Cozum::Duzelt(c) => c,
        _ => duyulan.to_string(),
    }
}

/// "Sketch aç" uygulama acma sayilir; ekrandaki dugmeyse tiklanir. Cizim belgesi acan sozler `solidworks`e kalir.
pub fn eyleme_cevir(cumle: &str, solidworks: bool) -> String {
    const CIZIM: &[&str] = &["sketch", "eskiz", "part", "parca", "assembly", "montaj", "drawing"];
    let Some(Parsed::Actions(a)) = Some(Parser::new().parse(cumle, 0)) else { return cumle.to_string() };
    match &a[..] {
        [Action::OpenApp { name }] if !solidworks || !sozcukler(name).iter().any(|w| CIZIM.iter().any(|c| w.starts_with(c))) => format!("\"{name}\" düğmesine tıkla"),
        _ => cumle.to_string(),
    }
}

/// SolidWorks arac cubugunun cogunu erisilebilirlik agacinda gostermez; sik soylenen araclari eklenir.
const SOLIDWORKS: &[&str] = &[
    "Sketch", "Features", "Evaluate", "Line", "Circle", "Arc", "Rectangle", "Spline", "Point", "Polygon", "Smart Dimension", "Trim Entities", "Offset Entities",
    "Mirror Entities", "Front Plane", "Top Plane", "Right Plane", "Extruded Boss", "Extruded Cut", "Revolved Boss", "Revolved Cut", "Fillet", "Chamfer", "Shell",
    "Linear Pattern", "Circular Pattern", "Hole Wizard", "Part", "Assembly", "Drawing", "Mate",
];

/// Yalniz dugme, menu, sekme ve arac adlari. Alan, belge, metin, baglanti ve liste satiri (sohbet, dosya) hic alinmaz.
fn adlar_sec(ogeler: &[Element], solidworks: bool) -> Vec<String> {
    let uygun = |r: &str| matches!(r, "button" | "menuitem" | "tab" | "checkbox" | "radio" | "combobox") || solidworks && r == "row";
    let mut v: Vec<String> = ogeler.iter().filter(|o| o.enabled && !o.password && uygun(&o.role)).filter_map(|o| ad_temizle(&o.name)).collect();
    if solidworks {
        v.extend(SOLIDWORKS.iter().map(|s| s.to_string()));
    }
    v.sort_by_cached_key(|a| fold(a));
    v.dedup_by(|a, b| fold(a) == fold(b));
    v
}

// Yalniz takilan pencerenin kimligini hatirla. Onceki adlar, metinler ve
// koordinatlar korunmaz. Ayni HWND baska surece gecerse gecikme uygulanmaz.
#[derive(PartialEq, Eq, Clone, Copy)]
struct Kimlik(isize, u32, u64);

fn bekle(son: Option<(Kimlik, Instant)>, kim: Kimlik, simdi: Instant) -> bool {
    son.is_some_and(|(k, t)| k == kim && simdi.saturating_duration_since(t) < Duration::from_millis(750))
}

fn hedef(d: &dyn Desktop) -> Option<ortak::WindowInfo> {
    let ben = std::process::id();
    // Ajan'in kendi cubugu ondeyse arkasindaki pencere kastedilir.
    let w = match d.foreground().ok()? {
        Some(w) if w.pid != ben => w,
        _ => d.windows().ok()?.into_iter().find(|w| w.pid != ben)?,
    };
    if w.elevated || guvenlik::is_blocked_window(&w) || guvenlik::is_banking_or_checkout(&w) {
        return None;
    }
    Some(w)
}

/// Ondeki pencereyi her komutta yeniden dogrula. Arka arkaya zaman asiminda
/// ikinci komutu ayni 450 ms boyunca bekletme.
pub fn ekran_adlari(d: &dyn Desktop) -> Option<(Vec<String>, bool)> {
    static OGELER: std::sync::OnceLock<ogeler::UiaElements> = std::sync::OnceLock::new();
    static TAKILAN: std::sync::Mutex<Option<(Kimlik, Instant)>> = std::sync::Mutex::new(None);
    let w = hedef(d)?;
    let kim = Kimlik(w.hwnd, w.pid, w.start_time);
    let solidworks = fold(&w.exe).ends_with("sldworks.exe");
    let son = *TAKILAN.lock().unwrap_or_else(|e| e.into_inner());
    let ogeler = if bekle(son, kim, Instant::now()) {
        vec![]
    } else {
        let o = OGELER.get_or_init(ogeler::UiaElements::new).list(&w, EN_COK_OGE, OKUMA_SURESI);
        if matches!(&o, Err(ortak::Error::Timeout)) {
            *TAKILAN.lock().unwrap_or_else(|e| e.into_inner()) = Some((kim, Instant::now()));
        }
        o.unwrap_or_default()
    };
    let v = adlar_sec(&ogeler, solidworks);
    // Listeleme surerken odak veya pencere degistiyse eski dugmelere dayanma.
    (!v.is_empty() && hedef(d)? == w).then_some((v, solidworks))
}

/// "/ekranagore ac|kapat"; bossa durumu soyler.
pub fn ayar_komutu(arg: &str) -> String {
    crate::ayarlar::Ayarlar::yol().map_or_else(|| "Ayar dosyası bulunamadı.".into(), |p| ayar_yaz(&p, arg))
}

fn ayar_yaz(yol: &std::path::Path, arg: &str) -> String {
    let acik = match fold(arg).as_str() {
        "ac" => true,
        "kapat" => false,
        _ => {
            let acik = crate::ayarlar::Ayarlar::yoldan_yukle(yol).ekrana_gore;
            return format!("Ekrana göre dinleme {}.", if acik { "açık. Kapatmak için “ekrana göre dinlemeyi kapat” de" } else { "kapalı. Açmak için “ekrana göre dinlemeyi aç” de" });
        }
    };
    match crate::ayarlar::Ayarlar::alanlari_kaydet(yol, &[("ekrana_gore", acik.into()), ("ekrana_gore_secildi", true.into())]) {
        Ok(()) if acik => "Ekrana göre dinleme açıldı. Yanlış duyduğum düğme ve menü adlarını ekrana bakıp düzelteceğim.".into(),
        Ok(()) => "Ekrana göre dinleme kapatıldı.".into(),
        Err(e) => format!("Ayar kaydedilemedi: {e}"),
    }
}

#[cfg(test)]
mod testler {
    use super::*;

    /// Temsili ekranlar; hepsi uydurma.
    fn ekran(ad: &str) -> Vec<String> {
        let s: &[&str] = match ad {
            "sw" => &[
                "Sketch", "Features", "Evaluate", "Line", "Circle", "Rectangle", "Smart Dimension", "Trim Entities", "Mirror Entities", "Front Plane", "Top Plane",
                "Right Plane", "Extruded Boss/Base", "Extruded Cut", "Fillet", "Chamfer", "Part", "Assembly", "Exit Sketch", "Options", "Save (Ctrl+S)", "Rebuild", "Shell",
            ],
            "sw-tr" => &[
                "Çizim", "Unsurlar", "Değerlendir", "Çizgi", "Daire", "Köşe Dikdörtgeni", "Akıllı Ölçümlendirme", "Ön Düzlem", "Üst Düzlem", "Sağ Düzlem", "Katı Ekstrüzyon",
                "Radyus", "Pah Kır", "Kabuk", "Kaydet", "Seçenekler", "Yeniden Oluştur", "Ayna Unsurlar",
            ],
            "ofis" => &[
                "Dosya", "Giriş", "Ekle", "Tasarım", "Düzen", "Başvurular", "Postalar", "Gözden Geçir", "Görünüm", "Kaydet", "Kalın", "İtalik", "Altı Çizili",
                "Biçim Boyacısı", "Yapıştır", "Bul", "Değiştir", "Stiller", "Paylaş", "Madde İşaretleri", "Numaralandırma", "Köprü", "Kenarlıklar", "Denklem",
            ],
            "web" => &[
                "Home", "Search", "Settings", "Downloads", "History", "Bookmarks", "Extensions", "Share", "Subscribe", "New Tab", "Library", "Shorts", "Next", "Previous",
                "Sign in", "Delete", "Profile", "Notifications", "Timeline", "Merge", "Comments",
            ],
            "sohbet" => &["Sohbetler", "Aramalar", "Durum", "Kanallar", "Topluluklar", "Emoji", "Ekle", "Gönder", "Sesli mesaj", "Arşivlenmiş", "Yıldızlı Mesajlar", "Ayarlar", "Çıkış yap", "Sohbeti sil"],
            _ => &["Oynat", "Karıştır", "Sıradaki", "Tekrarla", "Kitaplığın", "Sözler", "Beğenilen Şarkılar", "Çalma listesi oluştur", "Kuyruk", "Ses düzeyi", "Mini oynatıcı", "Hesabı kapat", "Premium satın al"],
        };
        s.iter().map(|x| x.to_string()).collect()
    }

    /// (soylenen, ekran, beklenen cumle)
    const OLUMLU: &[(&str, &str, &str)] = &[
        ("Skeçe tıkla", "sw", "Sketch'e tıkla"),
        ("skeç aç", "sw", "Sketch aç"),
        ("Layna geç.", "sw", "Line'a geç"),
        ("layn aracını seç", "sw", "Line aracını seç"),
        ("front pleyn seç", "sw", "Front Plane seç"),
        ("front pleyni seç", "sw", "Front Plane'i seç"),
        ("top pleyne tıkla", "sw", "Top Plane'e tıkla"),
        ("rayt pleyni seç", "sw", "Right Plane'i seç"),
        ("sörkıla tıkla", "sw", "Circle'a tıkla"),
        ("sirkıl aracını seç", "sw", "Circle aracını seç"),
        ("rektengıl aracını seç", "sw", "Rectangle aracını seç"),
        ("smart daymenşın seç", "sw", "Smart Dimension seç"),
        ("ekstrudıd kata tıkla", "sw", "Extruded Cut'a tıkla"),
        ("çemfıra tıkla", "sw", "Chamfer'a tıkla"),
        ("filite tıkla", "sw", "Fillet'e tıkla"),
        ("fark aç", "sw", "Part aç"),
        ("asembliyi seç", "sw", "Assembly'yi seç"),
        ("fiçırs sekmesine geç", "sw", "Features sekmesine geç"),
        ("ivalyueyt sekmesini aç", "sw", "Evaluate sekmesini aç"),
        ("mirır entitis seç", "sw", "Mirror Entities seç"),
        ("lütfen skeçe tıklar mısın?", "sw", "lütfen Sketch'e tıklar mısın"),
        ("bir skeç başlat", "sw", "bir Sketch başlat"),
        ("ribilda bas", "sw", "Rebuild'a bas"),
        ("şele tıkla", "sw", "Shell'e tıkla"),
        ("umsurlar sekmesine geç", "sw-tr", "Unsurlar sekmesine geç"),
        ("ratyusa tıkla", "sw-tr", "Radyus'a tıkla"),
        ("akılı ölçümlendirmeyi seç", "sw-tr", "Akıllı Ölçümlendirme'yi seç"),
        ("değerlendire tıkla", "sw-tr", ""),
        ("kabuğa tıkla", "sw-tr", "Kabuk'a tıkla"),
        ("köşe diktörtgenini seç", "sw-tr", "Köşe Dikdörtgeni'ni seç"),
        ("kaydede tıkla", "ofis", "Kaydet'e tıkla"),
        ("başfurular sekmesine geç", "ofis", "Başvurular sekmesine geç"),
        ("tazarım sekmesini aç", "ofis", "Tasarım sekmesini aç"),
        ("italiğe tıkla", "ofis", "İtalik'e tıkla"),
        ("biçim boyacısına bas", "ofis", ""),
        ("pişim boyacısını seç", "ofis", "Biçim Boyacısı'nı seç"),
        ("köbrüye tıkla", "ofis", "Köprü'ye tıkla"),
        ("numaralandırmaya tıkla", "ofis", ""),
        ("denglemi seç", "ofis", "Denklem'i seç"),
        ("setingse tıkla", "web", "Settings'e tıkla"),
        ("davnlodsa tıkla", "web", "Downloads'a tıkla"),
        ("histori sekmesine geç", "web", "History sekmesine geç"),
        ("bukmarksa tıkla", "web", "Bookmarks'a tıkla"),
        ("ekstenşınsa tıkla", "web", "Extensions'a tıkla"),
        ("laybreriye tıkla", "web", "Library'ye tıkla"),
        ("taymlayna geç", "web", "Timeline'a geç"),
        ("profayla tıkla", "web", "Profile'a tıkla"),
        ("nekst düğmesine bas", "web", "Next düğmesine bas"),
        ("notifikeyşınsa tıkla", "web", "Notifications'a tıkla"),
        ("topluluglar sekmesine geç", "sohbet", "Topluluklar sekmesine geç"),
        ("arjivlenmişe tıkla", "sohbet", "Arşivlenmiş'e tıkla"),
        ("karışdıra bas", "muzik", "Karıştır'a bas"),
        ("kitaplığına gir", "muzik", ""),
        ("begenilen şargılara gir", "muzik", "Beğenilen Şarkılar'a gir"),
    ];

    /// Ekranda karsiligi olmayan, baska ozellige ait, mesaj, soru ya da dikte olan sozler: hic dokunulmaz.
    const OLUMSUZ: &[(&str, &str)] = &[
        ("Ahmet'e skeçe tıkla yaz", "sw"), ("Ahmet'e yarın geliyorum yaz", "sohbet"), ("annene akşam yemeğe geliyorum de", "sohbet"), ("şunu yaz: layna geç", "sw"),
        ("skeç nasıl açılır", "sw"), ("skeçe tıklasam ne olur", "sw"), ("skeç nedir?", "sw"), ("layn aracı nerede?", "sw"), ("skeçe tıkladım", "sw"), ("skeçe tıklama", "sw"),
        ("hangi pleyni seç", "sw"), ("skeçe tıkla ve layn aracını seç", "sw"), ("skeçe tıkla, sonra kapat", "sw"), ("skeç", "sw"), ("evet", "sw"), ("hayır", "sw"), ("tamam", "ofis"),
        ("ışığı aç", "sw"), ("sesi aç", "muzik"), ("müziği aç", "muzik"), ("yeni sekme aç", "web"), ("Chrome'u aç", "web"), ("Discord'a geç", "sohbet"), ("WhatsApp'a gir", "web"),
        ("kapıyı aç", "ofis"), ("telefonu aç", "sohbet"), ("haritayı aç", "web"), ("onu aç", "sw"), ("buna tıkla", "sw"), ("buraya tıkla", "ofis"), ("ilk videoyu aç", "web"),
        ("üçüncü sekmeye geç", "web"), ("5'e tıkla", "sw"), ("beşe tıkla", "ofis"), ("enter'a bas", "sw"), ("escape tuşuna bas", "sw"), ("geri git", "web"), ("aşağı kaydır", "web"),
        ("Sketch'e tıkla", "sw"), ("line aracını seç", "sw"), ("Kaydet'e tıkla", "ofis"), ("kaydete tıkla", "ofis"), ("dosyayı aç", "ofis"), ("görünüm sekmesine geç", "ofis"),
        ("sol düzlemi seç", "sw-tr"), ("arka düzlemi seç", "sw-tr"), ("alt düzleme tıkla", "sw-tr"), ("left plane seç", "sw"), ("bottom plane seç", "sw"),
        ("öncekine geç", "muzik"), ("sonrakine tıkla", "muzik"), ("resme tıkla", "ofis"), ("tabloyu seç", "ofis"), ("yazdıra bas", "ofis"), ("kopyalaya tıkla", "ofis"),
        ("yardıma tıkla", "sw"), ("oyunu başlat", "muzik"), ("kitabı aç", "muzik"), ("filmi başlat", "muzik"), ("notlara gir", "ofis"), ("takvime geç", "ofis"),
        ("bugün hava nasıl", "web"), ("bana bir şarkı aç", "muzik"), ("Spotify'da Tarkan çal", "muzik"), ("YouTube'da lofi aç", "web"), ("25 dakika sonra çayı hatırlat", "sohbet"),
        ("köşeleri yuvarla", "sw"), ("ortasına 8 mm delik aç", "sw"), ("not al: skeçe tıkla", "sw"), ("bu dersi dinle", "sw"), ("müziği durdur", "muzik"), ("numaraları göster", "sw"),
        ("profesöre mesaj aç", "sohbet"), ("fırını aç", "ofis"), ("perdeyi aç", "ofis"), ("televizyonu aç", "muzik"), ("klimaya bas", "sw"), ("radyoyu aç", "muzik"), ("çantayı aç", "sw"),
        ("Ayşe'nin sohbetine gir", "sohbet"), ("mutfağa geç", "sohbet"), ("masaya geç", "ofis"), ("dolaba gir", "sw"), ("kırmızıyı seç", "ofis"), ("maviyi seç", "ofis"),
    ];

    fn say(ad: &str, olumlu: &[(&str, &str, &str)], olumsuz: &[(&str, &str)]) -> (usize, usize, usize, usize, usize) {
        let (mut dogru, mut sorulan, mut kacan, mut yanlis, mut bos_soru) = (0, 0, 0, 0, 0);
        for (m, e, bek) in olumlu.iter().filter(|x| !x.2.is_empty()) {
            match coz(m, &ekran(e)) {
                Cozum::Duzelt(c) if c == *bek => dogru += 1,
                Cozum::Duzelt(c) => { yanlis += 1; println!("YANLIS {m} -> {c} (beklenen {bek})"); }
                Cozum::Sor { cumle, .. } if cumle == *bek => { sorulan += 1; println!("soruldu {m} -> {cumle}"); }
                Cozum::Sor { cumle, .. } => { bos_soru += 1; println!("YANLIS SORU {m} -> {cumle}"); }
                Cozum::Aynen => { kacan += 1; println!("kacti {m}"); }
            }
        }
        let aynen = olumlu.iter().filter(|x| x.2.is_empty()).map(|x| (x.0, x.1));
        for (m, e) in olumsuz.iter().copied().chain(aynen) {
            match coz(m, &ekran(e)) {
                Cozum::Aynen => {}
                Cozum::Duzelt(c) => { yanlis += 1; println!("YANLIS {m} -> {c}"); }
                Cozum::Sor { cumle, .. } => { bos_soru += 1; println!("BOS SORU {m} -> {cumle}"); }
            }
        }
        println!("{ad}: olumlu {} (duzeltildi {dogru}, soruldu {sorulan}, kacti {kacan}); olumsuz {}; yanlis duzeltme {yanlis}, bosuna soru {bos_soru}",
            olumlu.iter().filter(|x| !x.2.is_empty()).count(), olumsuz.len() + olumlu.iter().filter(|x| x.2.is_empty()).count());
        (dogru, sorulan, kacan, yanlis, bos_soru)
    }

    /// Esikler `OLUMLU`/`OLUMSUZ` ile ayarlandi; bunlar sonradan yazildi.
    const AYRI_OLUMLU: &[(&str, &str, &str)] = &[
        ("sikeçe tıkla", "sw", "Sketch'e tıkla"), ("skeçi seç", "sw", "Sketch'i seç"), ("lineye tıkla", "sw", ""), ("lain aracını seç", "sw", "Line aracını seç"),
        ("firont pleyni seç", "sw", "Front Plane'i seç"), ("raytpleyne tıkla", "sw", "Right Plane'e tıkla"), ("tırim entitis seç", "sw", "Trim Entities seç"),
        ("simart dimenşına bas", "sw", "Smart Dimension'a bas"), ("ekstrudıd bosu seç", "sw", ""), ("opşınsa tıkla", "sw", "Options'a tıkla"), ("çamfer aracını seç", "sw", "Chamfer aracını seç"),
        ("ön düslemi seç", "sw-tr", "Ön Düzlem'i seç"), ("pag kır aracını seç", "sw-tr", "Pah Kır aracını seç"), ("aynı unsurları seç", "sw-tr", "Ayna Unsurlar'ı seç"),
        ("gözden keçir sekmesine geç", "ofis", "Gözden Geçir sekmesine geç"), ("madde işaretlerine tıkla", "ofis", ""), ("yapışdıra tıkla", "ofis", "Yapıştır'a tıkla"),
        ("kenarlığlara tıkla", "ofis", "Kenarlıklar'a tıkla"), ("postallar sekmesini aç", "ofis", "Postalar sekmesini aç"), ("altı cizili düğmesine bas", "ofis", ""), ("stilere tıkla", "ofis", "Stiller'e tıkla"),
        ("sörçe tıkla", "web", "Search'e tıkla"), ("şorts sekmesine geç", "web", "Shorts sekmesine geç"), ("privyus düğmesine tıkla", "web", "Previous düğmesine tıkla"),
        ("komentse tıkla", "web", "Comments'e tıkla"), ("mörçe tıkla", "web", "Merge'e tıkla"), ("dovnloads sekmesini aç", "web", "Downloads sekmesini aç"),
        ("aramalağa geç", "sohbet", "Aramalar'a geç"), ("ganallar sekmesine geç", "sohbet", "Kanallar sekmesine geç"), ("yıldıslı mesajlara gir", "sohbet", "Yıldızlı Mesajlar'a gir"),
        ("sıratakine geç", "muzik", "Sıradaki'ne geç"), ("tegrarlaya bas", "muzik", "Tekrarla'ya bas"), ("mini oynadıcıyı aç", "muzik", "Mini oynatıcı'yı aç"),
    ];
    const AYRI_OLUMSUZ: &[(&str, &str)] = &[
        ("sil düğmesine bas", "web"), ("dilite tıkla", "web"), ("göndere bas", "sohbet"), ("çöpü aç", "sohbet"), ("skypeı aç", "sw"), ("stilini seç", "sw"), ("patronu ara", "sohbet"),
        ("kilidi aç", "sw"), ("ketçabı aç", "sw"), ("çeketi seç", "sw"), ("leylaya tıkla", "sw"), ("alana tıkla", "sw"), ("partiye gir", "sw"), ("parkı seç", "sw"), ("parayı seç", "sw"),
        ("listeyi aç", "ofis"), ("köprüyü geç", "ofis"), ("dersi başlat", "ofis"), ("deseni seç", "ofis"), ("düzeni seç", "ofis"), ("bulut simgesine tıkla", "ofis"), ("halini seç", "ofis"),
        ("kaldırıma geç", "ofis"), ("salona geç", "sohbet"), ("kanepeyi seç", "sohbet"), ("dumanı aç", "sohbet"), ("aramızı aç", "sohbet"), ("gömleği seç", "sohbet"),
        ("sözleşmeyi aç", "muzik"), ("karıştırıcıyı aç", "muzik"), ("sıradan bir şey seç", "muzik"), ("koyunu seç", "muzik"), ("yolu aç", "web"), ("mercimeği seç", "web"), ("şortu seç", "web"),
        ("Ahmet'e skeçi gönder", "sw"), ("mesajda skeçe tıkla yaz", "sw"), ("skeçi kapat", "sw"), ("skeçi sil", "sw"), ("skeçi kaydet", "sw"), ("en son ne dedin", "sw"),
        ("dedem dün akşam bize geldi ve skeçi aç", "sw"), ("sence layn aracını mı seç", "sw"), ("kapağı aç", "sw-tr"), ("kayığı seç", "sw-tr"), ("radyatörü aç", "sw-tr"), ("daireyi aç", "sw"),
        ("üstteki düğmeye bas", "sw"), ("sağa tıkla", "sw-tr"), ("önü seç", "sw-tr"),
    ];

    #[test]
    fn olcum() {
        let a = say("ayar kumesi", OLUMLU, OLUMSUZ);
        let b = say("ayri kume", AYRI_OLUMLU, AYRI_OLUMSUZ);
        // Yanlis duzeltme hic olmaz; bosuna soru ayar kumesinde de.
        assert_eq!((a.3, a.4, b.3), (0, 0, 0));
        assert!(a.0 >= 45);
    }

    /// Ekranda olmayan gercek sozcukler butun ekranlarla denenir.
    #[test]
    fn gercek_sozcukler_dugme_adina_cevrilmez() {
        const SOZ: &str = "ağacı akvaryumu anahtarı arabayı ateşi balkonu bankayı bardağı bavulu bebeği bilgiyi bisikleti biberi buzdolabını caddeyi cebi ceketi cevizi çadırı çamuru çantayı çatalı \
            çaydanlığı çekmeceyi çiçeği çorabı çorbayı defteri denizi dolabı duvarı eldiveni elmayı evi eteği fırçayı fincanı fidanı formayı gazeteyi gemiyi gözlüğü güneşi halıyı havluyu hediyeyi hırkayı \
            ilacı ineği iskeleyi kabini kaleyi kapıyı karpuzu kasayı kaşığı kavanozu kaydırağı kazağı kediyi kemeri kestaneyi kilimi kiremidi koltuğu komşuyu konseri korkuyu köpeği kuleyi kumaşı kumbarayı \
            kuşu kutuyu lambayı limonu lokantayı makarnayı makası marketi masayı merdiveni meyveyi motoru musluğu mutfağı nehri okulu ormanı otobüsü öğretmeni paketi palmiyeyi pantolonu paradı parkı pastayı patatesi \
            peyniri pili portakalı raporu reçeteyi reklamı rüzgarı sabunu saksıyı sandalyeyi sarayı sepeti sınıfı sınavı sigortayı sirki sobayı sokağı sütü şapkayı şemsiyeyi şişeyi tabağı tavayı terliği topu \
            tarifi traktörü treni tuzu uçağı ütüyü valizi vazoyu yastığı yatağı yemeği yumurtayı yüzüğü zarfı zili kestirmeyi farkı işareti kararı durağı kanalı sorunu yorumu emeği seçimi geçidi cümleyi";
        let (mut yanlis, mut soru, mut n) = (vec![], vec![], 0);
        for e in ["sw", "sw-tr", "ofis", "web", "sohbet", "muzik"] {
            let adlar = ekran(e);
            for w in SOZ.split_whitespace() {
                for f in ["seç", "aç"] {
                    n += 1;
                    match coz(&format!("{w} {f}"), &adlar) {
                        Cozum::Aynen => {}
                        Cozum::Duzelt(c) => yanlis.push(format!("{e}: {w} {f} -> {c}")),
                        Cozum::Sor { cumle, .. } => soru.push(format!("{e}: {w} {f} -> {cumle}")),
                    }
                }
            }
        }
        println!("gercek sozcuk: {n} deneme, yanlis duzeltme {}, bosuna soru {}\n{yanlis:?}\n{soru:?}", yanlis.len(), soru.len());
        assert!(yanlis.is_empty());
        assert!(soru.len() * 100 <= n);
    }

    /// Ayar bittikten sonra yazildi. Ilk kosuda 61 olumsuzun biri ("histeriye gir") yanlis duzeltildi; a/o farki bu yuzden tam hata sayilir.
    #[test]
    fn son_kume() {
        let resim: Vec<String> = [
            "Brush Tool", "Eraser", "Layers", "Filters", "Adjustments", "Gradient", "Healing Brush", "Selection", "Transform", "Canvas Size", "Opacity", "Export",
            "Channels", "History", "Crop", "Zoom", "Undo", "Flatten Image", "Close Document",
        ].map(String::from).to_vec();
        let dilim: Vec<String> = [
            "Hazırla", "Önizleme", "Cihaz", "Dilimle", "Katman Yüksekliği", "Dolgu Yoğunluğu", "Destek", "Yapışma", "Filament", "Hızlar", "Tabla", "Yazdırmayı Başlat",
            "Dışa Aktar", "Döndür", "Ölçekle", "Tümünü Düzenle", "Projeyi Sil", "Kalibrasyon",
        ].map(String::from).to_vec();
        const OLUMLU: &[(bool, &str, &str)] = &[
            (true, "braş tula tıkla", "Brush Tool"), (true, "ireyzırı seç", "Eraser"), (true, "leyırs panelini aç", "Layers"), (true, "filtırsa gir", "Filters"),
            (true, "adcastmınts sekmesine geç", "Adjustments"), (true, "gredyınt aracını seç", "Gradient"), (true, "hiling braşı seç", "Healing Brush"),
            (true, "selekşına tıkla", "Selection"), (true, "transforma bas", "Transform"), (true, "kanvas sayza tıkla", "Canvas Size"), (true, "opasitiye tıkla", "Opacity"),
            (true, "eksporta bas", "Export"), (true, "çenıls sekmesine geç", "Channels"), (true, "kıropa tıkla", "Crop"), (true, "zuma tıkla", "Zoom"),
            (false, "hasırlaya tıkla", "Hazırla"), (false, "önislemeye geç", "Önizleme"), (false, "dilimleğe bas", "Dilimle"), (false, "gatman yüksekliğini seç", "Katman Yüksekliği"),
            (false, "dolgu yogunlugunu seç", "Dolgu Yoğunluğu"), (false, "tesdek sekmesine geç", "Destek"), (false, "yabışmaya tıkla", "Yapışma"), (false, "filamende tıkla", "Filament"),
            (false, "dışa akdara bas", "Dışa Aktar"), (false, "töndüre tıkla", "Döndür"), (false, "ölçegleye bas", "Ölçekle"), (false, "kalibirasyona gir", "Kalibrasyon"), (false, "tablağa tıkla", "Tabla"),
        ];
        const OLUMSUZ: &[(bool, &str)] = &[
            (true, "brokoliyi seç"), (true, "fragmanı aç"), (true, "leylağı seç"), (true, "filtre kahveyi aç"), (true, "filmleri aç"), (true, "krepi seç"), (true, "zamı aç"), (true, "grafiği aç"),
            (true, "koropa gir"), (true, "seleksiyonu kaldır"), (true, "arabaya gir"), (true, "çayı aç"), (true, "Mehmet'e braş tula tıkla yaz"), (true, "braş tul ne işe yarar"), (true, "opera'yı aç"),
            (true, "katmanları birleştir"), (true, "kapasiteyi seç"), (true, "ekspresi seç"), (true, "ekspertize gir"), (true, "krallığı seç"), (true, "kanepeye tıkla"), (true, "kanserle ilgili sayfayı aç"),
            (true, "geri al"), (true, "ileri sar"), (true, "transferi başlat"), (true, "trafiği aç"), (true, "ihracatı seç"), (true, "histeriye gir"), (true, "selamını aç"),
            (false, "hazırlığı başlat"), (false, "hastaneye gir"), (false, "cihazı kapat"), (false, "dilim pastayı seç"), (false, "dolmuşa gir"), (false, "desteyi aç"), (false, "filmi aç"), (false, "tabelayı seç"),
            (false, "tablete geç"), (false, "döneri seç"), (false, "döndürmeyi seç"), (false, "ölçeği seç"), (false, "kalori hesabını aç"), (false, "projeyi aç"), (false, "yazdırmayı durdur"), (false, "hazır mısın"),
            (false, "dolguyu seç"), (false, "yapıştırıcıyı aç"), (false, "yüksekliği seç"), (false, "hızlıyı seç"), (false, "tabağa bas"), (false, "katmanı aç"), (false, "kalite sekmesine geç"),
            (false, "yarın annemi ara"), (false, "ışıkları kapat"), (false, "Zeynep'e dilimleğe bas de"), (false, "destan aç"), (false, "cihatı ara"), (false, "talaşı seç"), (false, "önsözü aç"), (false, "önizleme nerede"),
            (false, "iki numaralı düğmeye bas"),
        ];
        let sec = |r: bool| if r { &resim } else { &dilim };
        let (mut dogru, mut sorulan, mut yanlis, mut bos) = (0, 0, vec![], vec![]);
        for (r, m, ad) in OLUMLU {
            match coz(m, sec(*r)) {
                Cozum::Duzelt(c) if c.contains(ad) => dogru += 1,
                Cozum::Sor { aday, .. } if aday == *ad => sorulan += 1,
                Cozum::Aynen => println!("kacti {m}"),
                Cozum::Duzelt(c) => yanlis.push(format!("{m} -> {c}")),
                Cozum::Sor { cumle, .. } => bos.push(format!("{m} -> {cumle}")),
            }
        }
        for (r, m) in OLUMSUZ {
            match coz(m, sec(*r)) {
                Cozum::Aynen => {}
                Cozum::Duzelt(c) => yanlis.push(format!("{m} -> {c}")),
                Cozum::Sor { cumle, .. } => bos.push(format!("{m} -> {cumle}")),
            }
        }
        println!("son kume: olumlu {} (duzeltildi {dogru}, soruldu {sorulan}); olumsuz {}; yanlis duzeltme {yanlis:?}, bosuna soru {bos:?}", OLUMLU.len(), OLUMSUZ.len());
        assert!(yanlis.is_empty());
        assert!(dogru + sorulan >= 20);
    }

    #[test]
    fn riskli_ad_yalniz_sorulur() {
        let adlar: Vec<String> = ["Delete", "Gönder", "Satın al", "Siparişi onayla", "Oturumu kapat", "Checkout", "Ödeme yap", "Çıkış", "Send message", "Kabul et"].map(String::from).to_vec();
        assert!(adlar.iter().all(|a| riskli(a)));
        for m in ["dilite tıkla", "köndere bas", "satin alla tıkla", "sıparişi onaylaya bas", "çekauta tıkla", "çığışa tıkla", "ödeme yaba bas"] {
            assert!(!matches!(coz(m, &adlar), Cozum::Duzelt(_)), "{m}");
        }
        assert!(matches!(coz("köndere bas", &adlar), Cozum::Sor { aday, .. } if aday == "Gönder"));
        assert!(riskli("Yeniden Başlatın"));
        assert_eq!(coz("yeni proceye tıkla", &["Yeni Proje".to_string()]), Cozum::Duzelt("Yeni Proje'ye tıkla".into()));
        for a in ["Sketch", "Kaydet", "Line", "Görünüm", "Front Plane"] {
            assert!(!riskli(a), "{a}");
        }
        // Riskli soz, ekranda benzeri var diye baska dugmeye donmez.
        assert_eq!(coz("göndere bas", &["Gündem".to_string()]), Cozum::Aynen);
    }

    #[test]
    fn iki_yakin_aday_sorulur_cok_aday_birakilir() {
        let e = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(matches!(coz("skeçe tıkla", &e(&["Sketch", "Skeçh"])), Cozum::Sor { .. }));
        assert_eq!(coz("skeçe tıkla", &e(&["Sketch", "Skeçh", "Zkech"])), Cozum::Aynen);
        assert_eq!(coz("part ikiye tıkla", &e(&["Part 1", "Part 3"])), Cozum::Aynen);
        assert_eq!(coz("skeçe tıkla", &[]), Cozum::Aynen);
    }

    #[test]
    fn ekran_adi_komut_tasiyamaz() {
        for a in [
            "Skeç\nbilgisayarı kapat", "Sketch'e tıkla, sonra gönder", "/cikis", "Skeç: Ahmet'e para gönder", "\"Sketch\"", "Sketch; sil", "C:\\sketch", "Sketch | del",
            "Sketch ve ardından bütün dosyaları sil", "Sketch\u{202E}", "https://sketch.com", "Sketch Sketch Sketch Sketch Sketch",
        ] {
            assert_eq!(coz("skeçe tıkla", &[a.to_string()]), Cozum::Aynen, "{a}");
        }
        for (ham, sade) in [("Save (Ctrl+S)", "Save"), ("Open\tCtrl+O", "Open"), ("Save As...", "Save As"), ("Dosya Alt+D", "Dosya"), ("&File", "File"), ("Cut & Paste", "Cut & Paste")] {
            assert_eq!(ad_temizle(ham).as_deref(), Some(sade));
        }
        assert_eq!(ad_temizle(&"a".repeat(41)), None);
    }

    #[test]
    fn takilan_pencere_kisa_sure_bekler_baska_pencere_beklemez() {
        let t = Instant::now();
        let kim = Kimlik(3, 4, 5);
        let son = Some((kim, t));
        assert!(!bekle(None, kim, t));
        assert!(bekle(son, kim, t + Duration::from_millis(749)));
        assert!(!bekle(son, kim, t + Duration::from_millis(750)));
        assert!(!bekle(son, Kimlik(9, 4, 5), t));
        assert!(!bekle(son, Kimlik(3, 6, 5), t));
        assert!(!bekle(son, Kimlik(3, 4, 7), t));
    }

    #[test]
    fn paralel_puanlama_iki_yarinin_sirasini_korur() {
        let adlar: Vec<_> = (0..201).map(|i| format!("Araç {i}")).collect();
        let sonuc = adaylar(&adlar, |ad| Some(Aday { ad, puan: 1.0, ilk_ses: true, ek: "", unlu_son: false }));
        assert!(sonuc.iter().map(|a| a.ad).eq(adlar.iter().map(String::as_str)));
    }

    fn oge(rol: &str, ad: &str) -> Element {
        Element {
            no: 1, role: rol.into(), name: ad.into(), value: Some("gizli değer".into()), rect: Default::default(), enabled: true, focused: false, password: false,
            hwnd: 0, runtime_id: vec![], acts: vec![],
        }
    }

    #[test]
    fn yalniz_arayuz_adlari_alinir() {
        let mut parola = oge("button", "Parola");
        parola.password = true;
        let v = vec![
            oge("button", "Ekle"), oge("tab", "Durum"), oge("menuitem", "Dosya"), oge("field", "Mesaj yaz"), oge("row", "Ayşe yarın görüşürüz"), oge("text", "Merhaba"),
            oge("document", "Mektup"), oge("link", "Haber başlığı"), oge("cell", "42 lira"), oge("combobox", "Yazı tipi"), oge("button", "ekle"), parola,
        ];
        assert_eq!(adlar_sec(&v, false), ["Dosya", "Durum", "Ekle", "Yazı tipi"]);
        let sw = adlar_sec(&[oge("row", "Ön Düzlem")], true);
        assert!(sw.contains(&"Ön Düzlem".to_string()) && sw.contains(&"Front Plane".to_string()));
    }

    #[test]
    fn duzeltilen_soz_tiklamaya_varir() {
        let ayristir = |m: &str| Parser::new().parse(m, 0);
        assert_eq!(ayristir("Sketch'e tıkla"), Parsed::ClickNamed("Sketch".into()));
        assert_eq!(ayristir(&eyleme_cevir("Filters aç", true)), Parsed::ClickNamed("Filters".into()));
        assert_eq!(eyleme_cevir("Sketch aç", true), "Sketch aç");
        // Tarayicidaki "Drawing" dugmesi uygulama ya da SolidWorks acmaz.
        assert_eq!(ayristir(&eyleme_cevir("Drawing aç", false)), Parsed::ClickNamed("Drawing".into()));
        assert_eq!(eyleme_cevir("Line aracını seç", true), "Line aracını seç");
        assert_eq!(duzelt("skeçe tıkla", &["Sketch".into()]), "Sketch'e tıkla");
        assert_eq!(duzelt("fark aç", &["Part".into()]), "fark aç");
    }

    #[test]
    fn ayar_sozle_acilir_kapanir() {
        let yol = std::env::temp_dir().join(format!("ajan-ekran-soz-{}.json", std::process::id()));
        std::fs::write(&yol, r#"{"ollama_model":"qwen3:8b","gelecekteki_alan":3}"#).unwrap();
        assert!(ayar_yaz(&yol, "").contains("kapalı"));
        ayar_yaz(&yol, "ac");
        let a = crate::ayarlar::Ayarlar::yoldan_yukle(&yol);
        assert!(a.ekrana_gore && a.ollama_model == "qwen3:8b" && !a.ilk_izin_soruldu);
        assert!(std::fs::read_to_string(&yol).unwrap().contains("gelecekteki_alan"));
        ayar_yaz(&yol, "kapat");
        assert!(!crate::ayarlar::Ayarlar::yoldan_yukle(&yol).ekrana_gore);
        let _ = std::fs::remove_file(&yol);
    }

    /// Ondeki pencereyi yalniz okur; adlari ve sureyi yazar.
    #[test]
    #[ignore = "gercek pencereyi okur"]
    fn canli_ekran_okunur() {
        let d = ogeler::WinDesktop::new();
        for _ in 0..3 {
            let bas = std::time::Instant::now();
            let v = ekran_adlari(&d);
            println!("{} ms, {:?}", bas.elapsed().as_millis(), v);
            assert!(bas.elapsed() < OKUMA_SURESI * 2);
        }
    }
}
