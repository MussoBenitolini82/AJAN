//! Ayni isi isteyen farkli yazilmis sozu tanir. Emin olunmayan her durumda "benzemiyor" der: kacan soz modele
//! gider, yanlis eslesen soz yanlis isi yapar.
//!
//! Soz fiillere, fiilin onundeki sozcukler de hal ekiyle biten obeklere ayrilir. Obekler yer degistirebilir,
//! obegin ici degistiremez ("ders programı" ile "program dersi" ayri seylerdir).

#[derive(Debug, Clone, Copy, PartialEq)]
enum Rol {
    /// Eksiz ya da iyelik ekli; "dersi" gibi belirsiz olanlar da burada.
    Yalin,
    Belirtme,
    Yonelme,
    Bulunma,
    Cikma,
}
use Rol::*;

#[derive(Debug)]
struct Soz {
    metin: String,
    cozum: Vec<(String, Rol)>,
    /// Hal eki tartismasiz: obek burada biter.
    kesin: bool,
    /// Ayri yazilmis tek harflik ek: "Sınıf A" ile "Sınıf E" ayni sey degildir.
    harf: Option<char>,
}
type Obek = Vec<Soz>;

#[derive(Debug)]
struct Yan {
    obekler: Vec<Obek>,
    fiil: &'static str,
}
#[derive(Debug)]
pub(super) struct Cumle(Vec<Yan>);

/// Fiil, genis zamani, "-(y)Ip" ve "-(y)In" govdesi.
const FIILLER: &[(&str, &str, &str)] = &[
    ("ac", "acar", "ac"),
    ("goster", "gosterir", "goster"),
    ("gir", "girer", "gir"),
    ("git", "gider", "gid"),
    ("ara", "arar", "aray"),
    ("bul", "bulur", "bul"),
    ("cal", "calar", "cal"),
    ("oynat", "oynatir", "oynat"),
    ("baslat", "baslatir", "baslat"),
    ("calistir", "calistirir", "calistir"),
    ("dinle", "dinler", "dinley"),
    ("izle", "izler", "izley"),
    ("sec", "secer", "sec"),
    ("tikla", "tiklar", "tiklay"),
    ("bas", "basar", "bas"),
    ("gec", "gecer", "gec"),
    ("getir", "getirir", "getir"),
    ("cik", "cikar", "cik"),
    ("durdur", "durdurur", "durdur"),
];
/// Birbirinin yerine gecebilenler; yalniz `YERLER` icin ("hesap aç" ile "hesaba gir", "sesi aç" ile "sese git" ayri islerdir).
const ACANLAR: &[&str] = &["ac", "goster", "gir", "git"];
const YERLER: &[&str] = &[
    "sayfa", "site", "ders", "kanal", "video", "liste", "menu", "klasor", "bolum", "haber", "ayar", "uygulama", "unite", "harita", "takvim", "galeri", "panel", "profil", "blog",
    "youtube", "google", "gmail", "instagram", "twitter", "facebook", "netflix", "spotify", "twitch", "wikipedia", "github", "eba", "whatsapp", "discord", "steam", "reddit", "linkedin",
    "pinterest", "tiktok", "trendyol", "hepsiburada",
];
/// Sonu ek gibi gorunen butun sozcukler: "türkü" turk + ü, "Emine" Emin + e degildir.
const BUTUN: &[&str] = &[
    "turku", "tarife", "posta", "kanada", "emine", "aliye", "semiha", "fatiha", "cemile", "halide", "saliha", "kamile", "nazife", "kursun", "altin", "kadin", "yasin", "aydin", "basin", "askeri",
    "tarihi", "siyasi", "necati", "fikri", "adres", "kafes", "otobus", "kampus", "virus", "ofis", "servis", "polis", "tenis", "meclis", "olay", "saray", "halay", "detay", "uzay", "koray",
    "kolay", "alay", "borsa", "usta", "banka", "porta", "forma", "roma", "makine", "hazine", "medine", "sahne", "cephe", "madde", "yemek", "kirmizi", "yildiz", "tanri", "komsu", "duygu", "vergi", "sergi",
    "cizgi", "bilgi", "gosteri", "yarisma", "hikaye", "resmi", "manzara", "kopru", "ordu", "kahve", "sevda", "arka", "marka", "hafta", "sure", "sira", "kisa", "tarla", "tarak", "kuran", "turan", "bodrum",
    "torun", "kanun", "sorun", "zengin", "vitrin", "metin", "cetin", "gelin", "engin", "selin", "berlin", "pekin", "kabin", "sahin", "harun", "burun", "koyun", "oyun", "burcu", "arzu", "hatice", "serdar",
    "martin", "justin", "robin", "burcin", "yalcin", "nilgun", "zeytin", "filistin", "bilgin", "latife", "serife", "naciye", "hayriye", "zihni", "kanuni", "sarki", "carsi", "kasaba", "araba",
    "ajanda", "asistan", "turkiye", "maliye", "belediye", "bakiye", "hediye", "tavsiye", "sanayi", "hindistan", "yunanistan", "pakistan", "kazakistan", "ozbekistan", "mardin", "mersin", "artvin",
    "samsun", "giresun", "benzin", "kantin",
];
/// "şehir" -> "şehri".
const UNLU_DUSEN: &[(&str, &str)] = &[
    ("sehr", "sehir"), ("resm", "resim"), ("nehr", "nehir"), ("metn", "metin"), ("fikr", "fikir"), ("beyn", "beyin"), ("sekl", "sekil"), ("kism", "kisim"), ("devr", "devir"), ("zihn", "zihin"),
    ("hacm", "hacim"), ("kayd", "kayit"), ("burn", "burun"),
];

const EKLER: &[(&str, Option<Rol>)] = &[
    ("i", Some(Belirtme)), ("u", Some(Belirtme)), ("yi", Some(Belirtme)), ("yu", Some(Belirtme)),
    ("a", Some(Yonelme)), ("e", Some(Yonelme)), ("ya", Some(Yonelme)), ("ye", Some(Yonelme)),
    ("da", Some(Bulunma)), ("de", Some(Bulunma)), ("ta", Some(Bulunma)), ("te", Some(Bulunma)),
    ("dan", Some(Cikma)), ("den", Some(Cikma)), ("tan", Some(Cikma)), ("ten", Some(Cikma)),
    ("in", None), ("un", None), ("nin", None), ("nun", None),
];
const HITAP: &[&str] = &["kanki", "kanka", "knk", "abi", "hocam", "canim", "kardesim"];
const SAYI: &[&str] = &[
    "bir", "iki", "uc", "dort", "bes", "alti", "yedi", "sekiz", "dokuz", "on", "yirmi", "otuz", "kirk", "elli", "altmis", "yetmis", "seksen", "doksan", "yuz", "bin", "milyon", "bucuk", "numara", "numarali",
    "nolu", "daha", "sey", "kez", "kere", "defa",
];

fn unlu(c: char) -> bool {
    matches!(c, 'a' | 'e' | 'i' | 'o' | 'u')
}
fn unluyle_biter(s: &str) -> bool {
    s.ends_with(unlu)
}
/// `fold` ı/i, o/ö ve u/ü ayrimini siler; kalan kadariyla unlu uyumu.
fn uyar(govde: &str, ek: &str) -> bool {
    let (Some(g), Some(e)) = (govde.chars().rev().find(|c| unlu(*c)), ek.chars().find(|c| unlu(*c))) else { return false };
    match e {
        // "youtubeda": sondaki e okunmaz.
        'a' if yer_mi(govde) => true,
        'a' => g != 'e',
        'e' => g != 'a',
        'i' => !matches!(g, 'o' | 'u'),
        _ => matches!(g, 'o' | 'u'),
    }
}
fn kes<'a>(w: &'a str, ekler: &[&str], unluden_sonra: bool, en_az: usize) -> Option<&'a str> {
    ekler.iter().find_map(|e| w.strip_suffix(e).filter(|g| g.len() >= en_az && unluyle_biter(g) == unluden_sonra && uyar(g, e)))
}
/// Unluyle baslayan ek dusunce govde: "kitab" -> "kitap", "sehr" -> "sehir".
fn sertlestir(g: &str) -> Vec<String> {
    let mut v = vec![g.to_string()];
    for (yumusak, sert) in [('g', 'k'), ('b', 'p'), ('d', 't')] {
        v.extend(g.strip_suffix(yumusak).map(|x| format!("{x}{sert}")));
    }
    v.extend(UNLU_DUSEN.iter().filter(|(k, _)| *k == g).map(|(_, t)| t.to_string()));
    v
}
fn butun(w: &str) -> bool {
    BUTUN.contains(&w)
}
/// Eki `son` ile baslayan govde listedeyse ("adres" + "ini"), kisa govde ("adre" + "sini") yanlistir.
fn uzun(g: &str, son: &str) -> Option<String> {
    Some(format!("{g}{son}")).filter(|x| butun(x))
}

fn cozumle(w: &str) -> (Vec<(String, Rol)>, bool) {
    let hepsi = |v: Vec<String>, r: Rol| v.into_iter().map(|g| (g, r)).collect::<Vec<_>>();
    if butun(w) {
        return (vec![(w.into(), Yalin)], false);
    }
    for (ek, r) in [("dan", Cikma), ("den", Cikma), ("tan", Cikma), ("ten", Cikma), ("da", Bulunma), ("de", Bulunma), ("ta", Bulunma), ("te", Bulunma)] {
        let Some(g) = w.strip_suffix(ek).filter(|g| g.len() >= 4 && uyar(g, ek)) else { continue };
        if g.ends_with(['f', 's', 't', 'k', 'c', 'h', 'p']) != ek.starts_with('t') && !(g.ends_with('c') && ek.starts_with('d')) {
            continue;
        }
        let v = if butun(g) {
            vec![g.to_string()]
        } else if let Some(k) = kes(g, &["sin", "sun"], true, 3) {
            uzun(k, "s").map_or(vec![k.to_string()], |u| vec![u])
        } else if let Some(k) = kes(g, &["in", "un"], false, 4) {
            [sertlestir(k), vec![g.to_string()]].concat()
        } else {
            vec![g.to_string()]
        };
        return (hepsi(v, r), true);
    }
    let hal = if w.ends_with(['a', 'e']) { Yonelme } else { Belirtme };
    if let Some(g) = kes(w, &["yi", "yu", "ya", "ye"], true, 3) {
        return (vec![(uzun(g, "y").unwrap_or(g.into()), hal)], true);
    }
    if let Some(g) = kes(w, &["sini", "sunu", "sina", "sine", "suna", "sune"], true, 3) {
        return (vec![(uzun(g, "s").unwrap_or(g.into()), hal)], true);
    }
    if let Some(g) = kes(w, &["ini", "unu", "ina", "ine", "una", "une"], false, 3) {
        let n = format!("{g}{}n", &w[g.len()..g.len() + 1]);
        if butun(&n) {
            return (vec![(n, hal)], true);
        }
        if g.len() >= 4 {
            return (hepsi([sertlestir(g), vec![n]].concat(), hal), true);
        }
    }
    let mut v = vec![(w.to_string(), Yalin)];
    if let Some(g) = kes(w, &["si", "su"], true, 3) {
        v.push((uzun(g, "s").unwrap_or(g.into()), Yalin));
    } else if let Some(g) = kes(w, &["i", "u"], false, 4) {
        v.extend(hepsi(sertlestir(g), Yalin));
    } else if let Some(g) = kes(w, &["a", "e"], false, 4) {
        let g = sertlestir(g);
        // "derse göster" ile "derse gir" eksiz bir "derse" uzerinden birlesmesin.
        if g.iter().any(|g| yer_mi(g)) {
            v.clear();
        }
        v.extend(hepsi(g, Yonelme));
    }
    (v, false)
}

/// Obegin icindeki sozcukte yalniz tamlayan eki onemsizdir: "matematiğin sayfası".
fn tamlayan(s: &str) -> Vec<String> {
    // "ayşenin": Ayşe de Ayşen de olabilir.
    match kes(s, &["in", "un"], false, 4).filter(|g| !butun(s) && !g.ends_with('n')) {
        Some(g) => [sertlestir(g), vec![s.into()]].concat(),
        None => vec![s.into()],
    }
}

impl Soz {
    fn yeni(metin: &str) -> Self {
        let (cozum, kesin) = cozumle(metin);
        Soz { metin: metin.into(), cozum, kesin, harf: None }
    }
}

/// `v[i]`de baslayan emir: fiil ve kac sozcuk surdugu. Olumsuzu ("açma", "açmaz mısın") ve sorusu ("açıyor musun") emir degildir.
fn fiil(v: &[&str], i: usize) -> Option<(&'static str, usize)> {
    let w = v[i];
    let rica = v.get(i + 1).is_some_and(|m| ["misin", "misiniz", "musun", "musunuz"].contains(m));
    FIILLER.iter().find_map(|&(f, genis, govde)| {
        if rica {
            let bil = w.strip_prefix(govde).is_some_and(|e| e == "abilir" || e == "ebilir");
            return (w == genis || bil).then_some((f, 2));
        }
        let ek = w.strip_prefix(f).is_some_and(|e| ["", "sana", "sene", "saniza", "senize"].contains(&e));
        // "basın", "bulun", "çalın" ad da olabilir.
        let cekim = w.strip_prefix(govde).is_some_and(|e| ["ip", "up"].contains(&e) || !["bas", "bul", "cal"].contains(&f) && ["in", "un", "iniz", "unuz"].contains(&e));
        (ek || cekim).then_some((f, 1))
    })
}

/// Kibar rica soru isaretiyle bitebilir: "açar mısın?"
pub(super) fn rica_mi(v: &[String]) -> bool {
    let v: Vec<&str> = v.iter().map(String::as_str).collect();
    (0..v.len()).any(|i| fiil(&v, i).is_some_and(|(_, n)| n == 2))
}

fn obekle(sozler: Vec<Soz>) -> Vec<Obek> {
    let mut v: Vec<Obek> = vec![];
    let mut ac = true;
    for s in sozler {
        let bitti = s.kesin;
        if ac {
            v.push(vec![]);
        }
        v.last_mut().unwrap().push(s);
        ac = bitti;
    }
    v
}

/// `None`: soz tam anlasilmadi, yalniz aynisiyla eslesir.
pub(super) fn coz(anahtar: &str) -> Option<Cumle> {
    let v: Vec<&str> = anahtar.split(' ').filter(|w| !w.is_empty()).collect();
    let ilk_fiil = (0..v.len()).find(|&i| fiil(&v, i).is_some())?;
    let mut yanlar: Vec<Yan> = vec![];
    let mut once: Vec<Soz> = vec![];
    // `bas`: cumlenin basi (yalniz dolgu gecti). `eklendi`: son sozcuge kesmeli eki baglandi.
    let (mut i, mut bas, mut eklendi) = (0, true, false);
    while i < v.len() {
        let w = v[i];
        if let Some((f, n)) = fiil(&v, i) {
            yanlar.push(Yan { obekler: obekle(std::mem::take(&mut once)), fiil: f });
            i += n;
            while i < v.len() && ["ve", "bakalim", "bakayim"].contains(&v[i]) {
                i += 1;
            }
            (bas, eklendi) = (false, false);
            continue;
        }
        let fiilden = !bas && once.is_empty();
        let fiile = i + 1 < v.len() && fiil(&v, i + 1).is_some();
        let sonda = i + 1 == v.len();
        let kesinden = once.last().is_some_and(|s| s.kesin);
        let dolgu = match w {
            "lutfen" | "bana" | "hemen" => true,
            "hadi" | "haydi" | "hele" => bas || fiilden || fiile || sonda,
            // "kanki grubunu aç": orada ad.
            _ if HITAP.contains(&w) => {
                let ad = |x: &&str| ["grup", "grub", "sohbet"].iter().any(|k| x.starts_with(k));
                fiilden && sonda || kesinden && (fiile || sonda) || bas && (ilk_fiil >= i + 3 && !v[i + 1..ilk_fiil].iter().any(|x| ad(&x)) || fiile)
            }
            // "bölüm bir" sayidir.
            "bir" | "bi" => (bas || fiilden || kesinden) && !sonda && (!fiile || kesinden) && !SAYI.contains(&v[i + 1]),
            "ya" => bas || fiilden || kesinden,
            _ => false,
        };
        if !dolgu {
            let ek = EKLER.iter().find(|(e, _)| *e == w).filter(|_| !once.is_empty() && !eklendi);
            let ek = ek.filter(|(e, _)| !e.starts_with(['y', 'n']) || once.last().is_some_and(|s| unluyle_biter(&s.metin)));
            // Ek olamayan tek harf addir: "Sayfa I", "Kanal E".
            let ek = ek.filter(|(e, _)| e.len() > 1 || once.last().is_some_and(|s| !s.metin.ends_with(['a', 'i', 'o', 'u']) && (*e != "e" || s.metin.chars().rev().find(|c| unlu(*c)) != Some('a'))));
            // Tamlayan ekinden sonra ad gelir: "Zoom in aç".
            let ek = ek.filter(|(_, r)| r.is_some() || !fiile && !sonda);
            eklendi = ek.is_some();
            match (ek, once.last_mut()) {
                (Some((e, Some(r))), Some(s)) => (s.cozum, s.kesin, s.harf) = (vec![(s.metin.clone(), *r)], true, e.chars().next().filter(|_| e.len() == 1)),
                (Some(_), _) => {}
                _ => once.push(Soz::yeni(w)),
            }
            bas = false;
        }
        i += 1;
    }
    // Devrik soz. "videoyu aç sesini kıs" ile "sesini aç videoyu kıs" karismasin diye artakalan, hal ekiyle bitmeli.
    let artan = obekle(once);
    if !artan.is_empty() {
        let tek = yanlar.len() == 1;
        let son = yanlar.last_mut()?;
        let kesin = artan.iter().all(|o| o.last().is_some_and(|s| s.kesin));
        if !kesin && !(tek && son.obekler.is_empty() && artan.len() == 1) {
            return None;
        }
        son.obekler.extend(artan);
    }
    yanlar.iter().any(|y| !y.obekler.is_empty()).then_some(Cumle(yanlar))
}

/// Fiilin asil nesnesi mi? "sayfasını aç" = "sayfasına gir", ama "Ahmet'i göster" != "Ahmet'e göster".
fn nesne(r: Rol, fiil: &str) -> bool {
    r == Yalin || r == if ["gir", "git", "tikla", "bas", "gec"].contains(&fiil) { Yonelme } else { Belirtme }
}

/// Iki obek ayni seyse ortak govdesi ve nesne olup olmadigi.
fn obek_ayni<'a>(a: &'a Obek, fa: &str, b: &Obek, fb: &str) -> Option<(&'a str, bool)> {
    let ((sa, ia), (sb, ib)) = (a.split_last()?, b.split_last()?);
    let ic = |x: &Soz, y: &Soz| x.metin == y.metin || tamlayan(&x.metin).iter().any(|g| tamlayan(&y.metin).contains(g));
    if sa.harf.zip(sb.harf).is_some_and(|(x, y)| x != y) {
        return None;
    }
    if ia.len() != ib.len() || !ia.iter().zip(ib).all(|(x, y)| ic(x, y)) {
        return None;
    }
    sa.cozum.iter().find_map(|(g, r)| {
        let n = nesne(*r, fa);
        sb.cozum.iter().any(|(h, q)| g == h && n == nesne(*q, fb) && (n || r == q)).then_some((g.as_str(), n))
    })
}

fn yer_mi(g: &str) -> bool {
    YERLER.contains(&g) || g.strip_suffix("ler").or(g.strip_suffix("lar")).is_some_and(|g| YERLER.contains(&g))
}

fn yan_ayni(a: &Yan, b: &Yan) -> bool {
    if a.obekler.len() != b.obekler.len() || a.fiil != b.fiil && !(ACANLAR.contains(&a.fiil) && ACANLAR.contains(&b.fiil)) {
        return false;
    }
    let mut kalan: Vec<&Obek> = b.obekler.iter().collect();
    let (mut nesneler, mut yer) = (0, true);
    for o in &a.obekler {
        let Some((k, (g, n))) = kalan.iter().enumerate().find_map(|(k, p)| Some((k, obek_ayni(o, a.fiil, p, b.fiil)?))) else { return false };
        kalan.remove(k);
        nesneler += n as usize;
        // "ses kanalına gir" katilir, "ses kanalını göster" katilmaz.
        yer &= !n || yer_mi(g) && !o.iter().any(|s| s.metin.starts_with("ses"));
    }
    a.fiil == b.fiil || nesneler == 1 && yer
}

pub(super) fn ayni(a: &Cumle, b: &Cumle) -> bool {
    a.0.len() == b.0.len() && a.0.iter().zip(&b.0).all(|(x, y)| yan_ayni(x, y))
}

/// Kayitli anahtarlardan `istek`e benzeyen tek anahtar; birden cogu benziyorsa hicbiri.
pub(super) fn tek<'a>(istek: &str, kayitlar: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    let c = coz(istek)?;
    // Eslesen sozcuklerin ilk iki harfi hep aynidir; cogu kayit cozulmeden elenir.
    let on: Vec<&str> = c.0.iter().flat_map(|y| &y.obekler).flatten().filter_map(|s| s.metin.get(..2)).collect();
    let mut bulunan = None;
    for k in kayitlar.filter(|k| on.iter().all(|o| k.contains(o))) {
        if bulunan != Some(k) && coz(k).is_some_and(|d| ayni(&c, &d)) {
            if bulunan.is_some() {
                return None;
            }
            bulunan = Some(k);
        }
    }
    bulunan
}
