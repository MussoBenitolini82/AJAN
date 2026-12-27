//! Sifir-LLM (~50 ms) aninda sistem, medya, uygulama ve URL komutlari.
//!
//! Sesli veya yazili kisa sistem komutlarini modele gondermeden yerel olarak
//! siniflandirir ve Windows uzerinde dogrudan calistirir.

use crate::pencere_duzen::{self, PencereIsi};
use guvenlik::fold;
use komut::{Parsed, Parser};

/// Yerel olarak aninda calistirilabilen komut turleri.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AnindaKomut {
    SesAc,
    SesKis,
    SesSustur,
    MedyaOynatDuraklat,
    MedyaDurdur,
    MedyaBaslat,
    MedyaSonraki,
    MedyaOnceki,
    EkraniKilitle,
    MasaustuGoster,
    EkranGoruntusu,
    UygulamaAc(&'static str),
    UrlAc(&'static str, &'static str),
    /// Tarayici, site adi, sabit adres: "Chrome'u aç ve YouTube'a gir".
    TarayicidaAc(&'static str, &'static str, &'static str),
}

/// Kullanici metnini katlayip son noktalama isaretlerini temizleyerek aninda
/// komut olarak siniflandirir. Eslesmezse `None` doner.
pub(crate) fn sinifla(metin: &str) -> Option<AnindaKomut> {
    crate::aliskanlik::coz(metin, sinifla_yeni)
}

fn sinifla_yeni(metin: &str) -> Option<AnindaKomut> {
    // Uzun istek komut degildir; katlamadan elenir.
    let metin = metin.trim();
    if metin.chars().nth(EN_UZUN).is_some() {
        return None;
    }
    let katli = katla(metin);
    let temiz = katli
        .trim_end_matches(|c: char| matches!(c, '!' | '?' | '.' | ':' | ',' | ';'))
        .trim();

    if temiz.is_empty() {
        return None;
    }
    if let Some(k) = sistem(temiz) {
        return Some(k);
    }
    // "sesi kısar mısın", "lütfen ekranı kilitle"
    let mut s = sade(&katli)?;
    // Ses tanima bazen sozu iki kez yazar: "sesi aç sesi aç".
    let yarisi = s.len() / 2;
    if s.len() > 8 && s.is_char_boundary(yarisi) && s[yarisi..].strip_prefix(' ') == Some(&s[..yarisi]) {
        s.truncate(yarisi);
    }
    let bak = |y: &str| sistem(y).or_else(|| acma_coz(y)).or_else(|| tarayicida_coz(y));
    // Cogu komut zaten yalindir; aday listesi ancak gerekince kurulur.
    bak(&s).or_else(|| yalinlar(&s).iter().skip(1).find_map(|y| bak(y)))
}

/// "chrome'u ac ve youtube'a gir", "chrome'u acip github'i ac": bilinen tarayici ve bilinen site,
/// baska hicbir soz yoksa. Fazladan is, olumsuzluk ya da bilinmeyen ad modele kalir.
fn tarayicida_coz(s: &str) -> Option<AnindaKomut> {
    let (bas, son) = [" acip ", " ac ve ", " ac sonra ", " ac "].iter().find_map(|a| s.split_once(a))?;
    let tarayici = ["Chrome", "Opera", "Edge"].into_iter().find(|t| takma_adlar(t).iter().any(|a| ad_mi(bas, a, Hal::Belirtme)))?;
    let (hedef, hal) = fiil_ayir(son, &["gir"])
        .map(|h| (h, Hal::Yonelme))
        .or_else(|| fiil_ayir(son, &["ac"]).map(|h| (h, Hal::Belirtme)))?;
    ACILANLAR.iter().find_map(|(k, adlar)| match k {
        AnindaKomut::UrlAc(ad, url) if adlar.iter().any(|a| ad_mi(hedef, a, hal)) => Some(AnindaKomut::TarayicidaAc(tarayici, *ad, *url)),
        _ => None,
    })
}

/// Kibar fiilin yalin bicimleri: "sesi kisabilir misin" -> "sesi kis". Koku belirsizse birkac aday doner.
fn yalinlar(s: &str) -> Vec<String> {
    let mut v = vec![s.to_string()];
    if let Some(k) = ["misin", "musun", "misiniz", "musunuz"].iter().find_map(|e| s.strip_suffix(e)).map(str::trim_end) {
        v.extend(["yabilir", "yebilir", "abilir", "ebilir", "ar", "er", "ir", "ur", "r"].iter().filter_map(|e| k.strip_suffix(e)).map(String::from));
    } else {
        v.extend(["sana", "sene", "iver", "uver", "in", "un", "yin", "iniz", "alim", "elim", "yelim"].iter().filter_map(|e| s.strip_suffix(e)).map(String::from));
    }
    v
}

fn sistem(temiz: &str) -> Option<AnindaKomut> {
    match temiz {
        // Medya / Ses
        "sesi ac" | "sesi arttir" | "sesi artir" | "sesi yukselt" | "ses ac" | "sesi biraz ac" | "sesi biraz daha ac"
        | "sesi biraz artir" | "sesi biraz yukselt" | "biraz sesi ac" | "sesi geri ac" => {
            Some(AnindaKomut::SesAc)
        }
        "sesi kis" | "sesi azalt" | "sesi dusur" | "ses kis" | "sesi biraz kis" | "sesi biraz daha kis" | "sesi biraz azalt" | "biraz sesi kis" => Some(AnindaKomut::SesKis),
        "sesi kapat" | "sustur" | "sessize al" | "sesi kes" | "sesi tamamen kapat" | "sesi tamamen kis" => Some(AnindaKomut::SesSustur),
        "muzigi durdur" | "sarkiyi durdur" | "muzigi duraklat" | "sarkiyi duraklat" | "videoyu durdur" | "videoyu duraklat"
        | "calan videoyu durdur" | "calan videoyu duraklat" => Some(AnindaKomut::MedyaDurdur),
        "muzigi baslat" | "sarkiyi baslat" | "videoyu devam ettir" | "videoyu baslat" | "videoyu oynat" | "muzigi devam ettir" => Some(AnindaKomut::MedyaBaslat),
        "oynat duraklat" => Some(AnindaKomut::MedyaOynatDuraklat),
        "sonraki sarki" | "sarkiyi gec" | "siradaki sarki" | "sonraki parca" | "sonraki sarkiya gec" | "siradaki sarkiya gec" | "sonraki sarkiyi ac"
        | "sonraki sarkiyi cal" | "sarkiyi atla" => {
            Some(AnindaKomut::MedyaSonraki)
        }
        "onceki sarki" | "onceki parca" | "onceki sarkiya don" | "onceki sarkiya gec" | "onceki sarkiyi ac" | "onceki sarkiyi cal" => Some(AnindaKomut::MedyaOnceki),

        // Sistem
        "ekrani kilitle" | "bilgisayari kilitle" | "oturumu kilitle" => {
            Some(AnindaKomut::EkraniKilitle)
        }
        "masaustunu goster" | "masaustune don" => Some(AnindaKomut::MasaustuGoster),
        "ekran goruntusu al" | "ss al" => Some(AnindaKomut::EkranGoruntusu),

        _ => None,
    }
}

/// Bundan uzun metin "X ac" gibi kisa bir komut degildir.
const EN_UZUN: usize = 160;

/// Bilinen uygulama ve siteler: katlanmis adlar ile ses tanimanin bozdugu yazimlar.
/// Eslesme tamdir; listede olmayan ad ayristiriciya ya da modele kalir.
const ACILANLAR: &[(AnindaKomut, &[&str])] = &[
    (
        AnindaKomut::UygulamaAc("WhatsApp"),
        &[
            "whatsapp", "whatsap", "whats app", "vatsap", "vatsapp", "vatsab", "vatsabi", "vat sab", "batsap",
            "batsab", "wp",
        ],
    ),
    (AnindaKomut::UygulamaAc("Chrome"), &["chrome", "google chrome", "krom", "google krom"]),
    (AnindaKomut::UygulamaAc("Opera"), &["opera"]),
    (AnindaKomut::UygulamaAc("Edge"), &["edge", "microsoft edge"]),
    (AnindaKomut::UygulamaAc("Spotify"), &["spotify", "spotifay"]),
    (AnindaKomut::UygulamaAc("Discord"), &["discord", "diskord"]),
    (AnindaKomut::UygulamaAc("Steam"), &["steam", "stim"]),
    (
        AnindaKomut::UygulamaAc("Riot Client"),
        &["lol", "league of legends", "riot", "riot games", "riot game", "riot client", "yoglu", "dayot", "dayot games"],
    ),
    (AnindaKomut::UygulamaAc("Not Defteri"), &["not defteri", "notepad"]),
    (AnindaKomut::UygulamaAc("Hesap Makinesi"), &["hesap makinesi", "calc"]),
    (AnindaKomut::UygulamaAc("VS Code"), &["vs code", "vscode", "visual studio code"]),
    (AnindaKomut::UygulamaAc("Claude"), &["claude", "claud", "klod"]),
    (AnindaKomut::UygulamaAc("Antigravity"), &["antigravity", "anti gravity", "antigraviti"]),
    (AnindaKomut::UygulamaAc("SolidWorks"), &["solidworks", "solid works", "solid", "sw", "solidvorks"]),
    (AnindaKomut::UygulamaAc("Obsidian"), &["obsidian", "obsidiyen", "obsidyan"]),
    (AnindaKomut::UygulamaAc("CodeBlocks"), &["codeblocks", "code blocks"]),
    (AnindaKomut::UygulamaAc("Word"), &["word", "microsoft word"]),
    (AnindaKomut::UygulamaAc("Excel"), &["excel", "microsoft excel", "eksel"]),
    (AnindaKomut::UygulamaAc("PowerPoint"), &["powerpoint", "power point", "pavirpoynt"]),
    (
        AnindaKomut::UrlAc("YouTube", "https://www.youtube.com"),
        &["youtube", "you tube", "yutub", "yutup"],
    ),
    (AnindaKomut::UrlAc("Google", "https://www.google.com"), &["google", "gugil"]),
    (AnindaKomut::UrlAc("Gmail", "https://mail.google.com"), &["gmail"]),
    (AnindaKomut::UrlAc("GitHub", "https://github.com"), &["github", "git hub"]),
    (AnindaKomut::UrlAc("Instagram", "https://www.instagram.com"), &["instagram", "insta"]),
];

/// Uygulamanin bilinen yazimlari; pencere duzenleyici de ayni adlari tanir.
pub(crate) fn takma_adlar(ad: &str) -> &'static [&'static str] {
    ACILANLAR
        .iter()
        .find(|(k, _)| matches!(k, AnindaKomut::UygulamaAc(a) if *a == ad))
        .map_or(&[], |(_, adlar)| *adlar)
}

/// Sesce karsilastirma icin bilinen adlar ve okunuslari.
pub(crate) fn okunuslar() -> Vec<(&'static str, &'static [&'static str])> {
    ACILANLAR.iter().filter_map(|(k, adlar)| match k {
        AnindaKomut::UygulamaAc(a) | AnindaKomut::UrlAc(a, _) => Some((*a, *adlar)),
        _ => None,
    }).collect()
}

/// Hicbir bilinen komut ya da kurulu uygulama tam tutmuyor: okunusundan aranabilir.
pub(crate) fn acma_belirsiz(metin: &str) -> bool {
    let f = fold(metin);
    let ad = f.trim_end_matches(|c: char| !c.is_alphanumeric()).strip_suffix(" ac").unwrap_or(&f);
    let ad = ad.split(['\'', '’', '‘']).next().unwrap_or(ad).trim();
    sinifla(metin).is_none() && !ogeler::uygulama_adlari().iter().any(|a| fold(a) == ad)
}

/// Adin aldigi hal eki.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Hal {
    /// "Chrome'u"
    Belirtme,
    /// "Riot Games'e"
    Yonelme,
}

/// `hedef` tam olarak `ad` ya da adin istenen haldeki bicimi mi? Ek bitisik, kesmeli
/// ya da ses tanimanin yazdigi gibi ayri olabilir.
pub(crate) fn ad_mi(hedef: &str, ad: &str, hal: Hal) -> bool {
    let Some(kalan) = hedef.strip_prefix(ad) else { return false };
    if kalan.is_empty() {
        return true;
    }
    let ek = kalan.strip_prefix(' ').unwrap_or(kalan);
    let ek = ek.strip_prefix('\'').unwrap_or(ek);
    // "not defteri-ni", "hesap makinesi-ne", "dosya gezgini-ni"
    let iyelik = ["defteri", "makinesi", "gezgini"].iter().any(|s| ad.ends_with(s));
    match hal {
        Hal::Belirtme => matches!(ek, "i" | "u" | "yi" | "yu") || (iyelik && ek == "ni"),
        Hal::Yonelme => matches!(ek, "e" | "a" | "ye" | "ya") || (iyelik && ek == "ne"),
    }
}

/// Cumle basindaki uygulama adinin aldigi ek.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ek {
    Yalin,
    Belirtme,
    Yonelme,
    /// "WhatsApp'ta", "WhatsApp'tan"
    Bulunma,
}

/// Katlanmis sozcuklerin basindaki bilinen uygulama, eki ve kapladigi sozcuk sayisi.
pub(crate) fn uygulama_basi(s: &[&str]) -> Option<(&'static str, Ek, usize)> {
    const BULUNMA: &[&str] = &["ta", "te", "da", "de", "tan", "ten", "dan", "den", "nda", "nde", "ndan", "nden"];
    for (k, adlar) in ACILANLAR {
        let AnindaKomut::UygulamaAc(ad) = k else { continue };
        for a in *adlar {
            // Ek ayri yazilmis olabilir: once uzun bicime bakilir.
            for n in (1..=s.len().min(a.split(' ').count() + 1)).rev() {
                let hedef = s[..n].join(" ");
                let ek = match hedef.strip_prefix(a) {
                    None => continue,
                    Some("") => Ek::Yalin,
                    Some(e) if BULUNMA.contains(&e.trim_start_matches([' ', '\''])) => Ek::Bulunma,
                    Some(_) if ad_mi(&hedef, a, Hal::Belirtme) => Ek::Belirtme,
                    Some(_) if ad_mi(&hedef, a, Hal::Yonelme) => Ek::Yonelme,
                    Some(_) => continue,
                };
                return Some((ad, ek, n));
            }
        }
    }
    None
}

/// Istek modele giderken onceden acilabilecek uygulama: "WhatsApp'ı açıp ...", "Not Defteri'ne şunu yaz: ...".
/// Yalniz `ACILANLAR`daki uygulamalar; adres, terminal ve kurulum buradan gecmez.
pub(crate) fn onden_acilacak(metin: &str) -> Option<&'static str> {
    const AC: &[&str] = &["ac", "acip", "acsana", "baslat", "baslatip"];
    const IS: &[&str] = &["yaz", "gonder", "yolla", "at", "ara", "arat", "bul", "bak", "gir", "oynat", "cal", "ac"];
    if acmaktan_vazgecti(metin) || matches!(karar::karar_ver(metin), karar::Karar::Sor(_) | karar::Karar::Model { neden: "soru", .. }) {
        return None;
    }
    let katli = fold(metin).replace(['’', '‘', '`', '´'], "'");
    let s: Vec<&str> = katli
        .split_whitespace()
        .map(|w| w.trim_matches(|c: char| ".,!?:;…\"“”".contains(c)))
        .filter(|w| !w.is_empty())
        .collect();
    let bas = s.iter().take_while(|w| matches!(**w, "lutfen" | "hadi" | "hey" | "ajan" | "simdi" | "hemen" | "bi" | "kanka" | "abi")).count();
    // "Ahmet'e WhatsApp'tan ...": alicidan sonra da gelebilir.
    let alicili = |i: usize| i > bas && ["'e", "'a", "'ye", "'ya"].iter().any(|e| s[i - 1].ends_with(e));
    let (ad, ek, i) = (bas..s.len().min(bas + 4))
        .filter(|i| *i == bas || alicili(*i))
        .find_map(|i| uygulama_basi(&s[i..]).map(|(ad, ek, n)| (ad, ek, i + n)))?;
    let son = s.last()?;
    let olumsuz = ["ma", "me"].iter().any(|e| {
        son.strip_suffix(e).is_some_and(|k| AC.contains(&k) || IS.contains(&k) || matches!(k, "kapat" | "oku" | "sil" | "dokun"))
    });
    let acik = match ek {
        Ek::Belirtme | Ek::Yalin => s.get(i).is_some_and(|w| AC.contains(w)),
        Ek::Yonelme => s[i..].iter().take(3).any(|w| *w == "yaz") || *son == "yaz",
        Ek::Bulunma => IS.contains(son) || s[i..].iter().take(4).any(|w| matches!(*w, "yaz" | "gonder")),
    };
    (acik && !olumsuz).then_some(ad)
}

/// Sadece uygulama acma isteginden hemen sonra gelen geri alma sozunu tanir.
/// Mesaj, dikte veya arama icerigindeki "vazgectim" komut sayilmaz.
pub(crate) fn acmaktan_vazgecti(metin: &str) -> bool {
    let katli = fold(metin).replace(['’', '‘'], "'");
    let sozler: Vec<_> = katli.split(|c: char| !c.is_alphanumeric() && c != '\'')
        .filter(|s| !s.is_empty()).collect();
    // "yok gerek kalmadi" dahil en uzun geri alma kalibi uc sozcuk.
    (1..=3.min(sozler.len().saturating_sub(1))).any(|n| {
        let (istek, son) = sozler.split_at(sozler.len() - n);
        crate::soru::vazgec_mi(&son.join(" "))
            && matches!(sinifla(&istek.join(" ")), Some(AnindaKomut::UygulamaAc(_) | AnindaKomut::TarayicidaAc(..)))
    })
}

/// Kullanici daha konusurken, sozun duyulan basindan acilmaya baslanabilecek uygulama.
/// Yalniz tek pencereli uygulamalar: istek bitince yeniden acilsalar da ikinci pencere cikmaz. Tarayicilar ve
/// Office bu yuzden yoktur (Office ayrica Ctrl basiliyken guvenli kip sorar). Ekrandaki bir seye deginen istekte
/// ondeki pencere degismesin.
pub(crate) fn konusurken_acilacak(metin: &str) -> Option<&'static str> {
    const TEK: &[&str] = &["WhatsApp", "Spotify", "Discord", "Steam"];
    const EKRANDAKI: &[&str] = &["bu", "su", "bun", "sun", "bura", "sura", "burd", "surd", "ekran", "secili", "sectig", "sectik", "ondeki", "acik", "pano", "kopyala"];
    const VAZGECTI: &[&str] = &["vazgec", "bosver", "iptal", "yok", "hayir", "dur"];
    // Uygulama simdi degil, hatirlaticida ya da saatinde gerekir.
    const SONRA: &[&str] = &["hatirla", "alarm", "zamanla", "yarin"];
    let katli = fold(metin);
    let sozler = || katli.split(|c: char| !c.is_alphanumeric());
    if sozler().any(|w| VAZGECTI.contains(&w) || SONRA.iter().any(|e| w.starts_with(e)) || EKRANDAKI.iter().any(|e| if e.len() < 4 { ekrandaki_isaret(w, e) } else { w.starts_with(e) })) {
        return None;
    }
    onden_acilacak(metin).filter(|a| TEK.contains(a))
}
/// "bu", "bunu", "sundan"; "bugun", "bul" ya da "sunum" degil.
fn ekrandaki_isaret(soz: &str, kok: &str) -> bool {
    soz.strip_prefix(kok).is_some_and(|k| matches!(k, "" | "u" | "a" | "un") || ["da", "la", "unla"].iter().any(|e| k.starts_with(e)))
}
/// Acmayi baslatir, beklemez. false: uygulama kurulu degil.
pub(crate) fn acmaya_basla(ad: &'static str) -> bool {
    calistir(AnindaKomut::UygulamaAc(ad))
}

/// Katlar, sozcuklerin kenarindaki noktalamayi ve nezaket sozlerini atar.
pub(crate) fn sadelestir(metin: &str) -> Option<String> {
    if metin.chars().count() > EN_UZUN {
        return None;
    }
    sade(&katla(metin))
}

fn katla(metin: &str) -> String {
    fold(metin).replace(['’', '‘', '`', '´'], "'")
}

/// `sadelestir`in katlanmis metin isteyen kismi.
fn sade(katli: &str) -> Option<String> {
    let mut s: Vec<&str> = katli
        .split(' ')
        .map(|w| w.trim_matches(|c: char| ".,!?:;…\"“”".contains(c)))
        .filter(|w| w.contains(char::is_alphanumeric))
        .collect();
    while matches!(
        s.first(),
        Some(&("lutfen" | "hadi" | "bi" | "bir" | "abi" | "ajan" | "kanka" | "simdi" | "hemen" | "ya" | "sey" | "hey" | "alo" | "haydi" | "bana" | "tamam" | "peki"
            | "e" | "ee" | "eee" | "i" | "ii" | "iii" | "hm" | "hmm" | "de"))
    ) {
        s.remove(0);
    }
    while matches!(s.last(), Some(&("lutfen" | "acaba"))) {
        s.pop();
    }
    (!s.is_empty()).then(|| s.join(" "))
}

/// Cumle bu fiillerden biriyle bitiyorsa oncesini verir.
pub(crate) fn fiil_ayir<'a>(cumle: &'a str, fiiller: &[&str]) -> Option<&'a str> {
    fiiller.iter().find_map(|f| cumle.strip_suffix(f)?.strip_suffix(' '))
}

/// "X'i ac", "X'e gir": X listede tam olarak varsa. `s` sadelesmis ve yalindir.
fn acma_coz(s: &str) -> Option<AnindaKomut> {
    const AC: &[&str] = &[
        "ac", "baslat",
    ];
    const GIR: &[&str] = &["gir"];
    let (hedef, hal) = fiil_ayir(s, AC)
        .map(|h| (h, Hal::Belirtme))
        .or_else(|| fiil_ayir(s, GIR).map(|h| (h, Hal::Yonelme)))
        // Konusurken fiil basa gelir: "aç chrome'u".
        .or_else(|| s.strip_prefix("ac ").map(|h| (h, Hal::Belirtme)))?;
    // "youtube'u hemen aç", "chrome'u da aç"
    let hedef = [" hemen", " tekrar", " yeniden", " acilen", " bir", " bi", " da", " de"].iter().find_map(|e| hedef.strip_suffix(e)).unwrap_or(hedef);
    ACILANLAR.iter().find(|(_, adlar)| adlar.iter().any(|a| ad_mi(hedef, a, hal))).map(|(k, _)| *k)
}

fn duyuyor_mu(metin: &str) -> bool {
    let Some(s) = sadelestir(metin) else { return false };
    let s = s.strip_prefix("alo ").or_else(|| s.strip_prefix("merhaba ")).unwrap_or(&s);
    matches!(
        s,
        "sesim geliyor mu"
            | "sesim geliyormu"
            | "sesim sana geliyor mu"
            | "sesimi duyuyor musun"
            | "sesimi duyabiliyor musun"
            | "sesimi aliyor musun"
            | "beni duyuyor musun"
            | "beni duyabiliyor musun"
            | "duyuyor musun"
            | "duyuyor musun beni"
            | "orada misin"
            | "burada misin"
    )
}

/// Tek basina yazilmis alan adi -> acilacak adres. Yol, port, kullanici adi ve IP kabul edilmez.
fn alan_adi(metin: &str) -> Option<String> {
    // Dosya uzantisiyla karismayan yaygin alanlar; gerisi "www." ya da "https://" ister.
    const YAYGIN: &[&str] = &[
        "com", "net", "org", "edu", "gov", "tr", "tv", "io", "dev", "gg", "co", "me", "info", "xyz", "online",
        "site", "shop", "blog", "uk", "de", "fr", "nl", "eu", "us",
    ];
    // "www." ile bile dosya sayilanlar.
    const DOSYA: &[&str] = &[
        "exe", "bat", "cmd", "msi", "dll", "lnk", "scr", "pif", "vbs", "ps", "txt", "pdf", "doc", "docx", "xls",
        "xlsx", "ppt", "pptx", "csv", "json", "xml", "zip", "rar", "png", "jpg", "jpeg", "gif", "mov", "py", "js",
        "rs", "md", "html", "htm",
    ];
    // DOS'tan kalma .com programlari.
    const DOS: &[&str] = &["command", "format", "more", "tree", "mode", "edit", "chcp", "diskcopy", "diskcomp"];

    let t = metin.trim().trim_end_matches(['.', ',', '!', '?', ';', ':']);
    if !t.is_ascii() || t.len() > 260 {
        return None;
    }
    // ASCII oldugu icin kucuk harfe cevirmek adresi degistirmez.
    let t = t.to_ascii_lowercase();
    let (sema, kalan) = match t.split_once("://") {
        Some((s @ ("http" | "https"), k)) => (Some(s), k),
        Some(_) => return None,
        None => (None, t.as_str()),
    };
    let host = kalan.strip_suffix('/').unwrap_or(kalan);
    let etiketler: Vec<&str> = host.split('.').collect();
    let gecerli = host.len() <= 253
        && etiketler.len() >= 2
        && etiketler.iter().all(|e| {
            !e.is_empty()
                && e.len() <= 63
                && e.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                && !e.starts_with('-')
                && !e.ends_with('-')
                // Benzer harfli sahte adlar gizlenebilir.
                && !e.starts_with("xn--")
        });
    let (son, ad) = (*etiketler.last()?, etiketler[0]);
    if !gecerli || !(2..=24).contains(&son.len()) || !son.bytes().all(|b| b.is_ascii_alphabetic()) {
        return None;
    }
    if DOSYA.contains(&son) {
        return None;
    }
    let acikca = sema.is_some() || (ad == "www" && etiketler.len() >= 3);
    if !acikca {
        let com_dosyasi = son == "com" && etiketler.len() == 2 && (ad.len() == 1 || DOS.contains(&ad));
        if com_dosyasi || !YAYGIN.contains(&son) {
            return None;
        }
    }
    Some(format!("{}://{host}", sema.unwrap_or("https")))
}

/// Cozumlenmis istek; calistirma ayridir.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Istek {
    Komut(AnindaKomut),
    Duyuyorum,
    /// Dogrulanmis http/https adresi.
    Site(String),
    Pencere(PencereIsi),
}

fn coz(metin: &str) -> Option<Istek> {
    if let Some(k) = sinifla(metin) {
        return Some(Istek::Komut(k));
    }
    if duyuyor_mu(metin) {
        return Some(Istek::Duyuyorum);
    }
    // Ayristiricinin zaten bildigi komut ("pencereyi buyut") golgelenmez.
    if Parser::new().parse(metin, 0) != Parsed::NotInstant {
        return None;
    }
    alan_adi(metin).map(Istek::Site).or_else(|| pencere_duzen::coz(metin).map(Istek::Pencere))
}

fn engellenir(istek: &Istek) -> bool {
    matches!(
        istek,
        Istek::Site(_)
            | Istek::Pencere(_)
            | Istek::Komut(
                AnindaKomut::UygulamaAc(_)
                    | AnindaKomut::UrlAc(..)
                    | AnindaKomut::TarayicidaAc(..)
                    | AnindaKomut::EkraniKilitle
                    | AnindaKomut::MasaustuGoster
                    | AnindaKomut::EkranGoruntusu
            )
    )
}

/// Metin bir aninda komutla eslesiyorsa yerel olarak calistirir ve kisa Turkce
/// onay mesaji dondurur. Eslesmezse ya da uygulama burada acilamiyorsa `None` doner.
/// `engel`: durdurulmusken ya da dokunulmayan kiplerde uygulama, site, pencere ve masaustu islerinin
/// yerine verilecek cevap. Ses ve medya tuslari engellenmez.
pub fn dene_calistir(metin: &str, engel: Option<&str>) -> Option<String> {
    let istek = coz(metin)?;
    if let Some(m) = engel.filter(|_| engellenir(&istek)) {
        return Some(m.into());
    }
    match istek {
        Istek::Komut(k @ (AnindaKomut::MedyaDurdur | AnindaKomut::MedyaBaslat)) => Some(medya_yap(k)),
        Istek::Komut(k) if calistir(k) => Some(onay_mesaji(k)),
        Istek::Komut(AnindaKomut::SesSustur) => Some("Ses kapatılamadı; ses aygıtına ulaşılamıyor.".into()),
        Istek::Komut(_) => None,
        // Soru yaziyla da gelebilir.
        Istek::Duyuyorum => Some("Evet, buradayım; mesajın bana ulaşıyor.".into()),
        Istek::Site(url) => {
            adres_ac(&url);
            Some(format!("{} açılıyor…", url.split_once("://").map_or(url.as_str(), |(_, h)| h)))
        }
        Istek::Pencere(p) => pencere_duzen::uygula(&p),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
enum Medya {
    Oldu,
    /// Dokunulacak oynatici yok.
    Yok,
    /// Baslatmak istendi ama bir oynatici zaten caliyor.
    ZatenCaliyor,
}

/// Baska bir sey calarken duran Spotify de baslatilmaz.
#[cfg(any(windows, test))]
fn spotify_denensin(durdur: bool, r: Option<Medya>) -> bool {
    durdur || !matches!(r, Some(Medya::Oldu | Medya::ZatenCaliyor))
}

/// Duraklatma/baslatma yonludur: duran muzik "durdur" denince baslamaz.
fn medya_yap(k: AnindaKomut) -> String {
    let durdur = k == AnindaKomut::MedyaDurdur;
    #[cfg(windows)]
    let r = {
        // Spotify kendini Windows'un oynatici listesine hep yazmaz. Baslatirken yalniz baska baslayan yoksa denenir.
        let r = win::medya(durdur);
        if spotify_denensin(durdur, r) && win::spotify(durdur) { Some(Medya::Oldu) } else { r }
    };
    #[cfg(not(windows))]
    let r: Option<Medya> = None;
    match r {
        Some(Medya::Oldu) => onay_mesaji(k),
        Some(_) if durdur => "Çalan bir şey yok.".into(),
        Some(_) => "Başlatılacak bir şey yok ya da zaten çalıyor.".into(),
        // Windows'un medya denetimine ulasilamadi: tek secenek oynat/duraklat tusu.
        None => {
            calistir(AnindaKomut::MedyaOynatDuraklat);
            onay_mesaji(AnindaKomut::MedyaOynatDuraklat)
        }
    }
}

/// Hangi oynaticilara dokunulacak: `calan[i]` caliyor mu, `etkin` Windows'un sectigi oynatici.
#[cfg(any(windows, test))]
fn medya_sec(durdur: bool, calan: &[bool], etkin: Option<usize>) -> Vec<usize> {
    if durdur {
        (0..calan.len()).filter(|&i| calan[i]).collect()
    } else if calan.contains(&true) {
        Vec::new()
    } else {
        etkin.or((!calan.is_empty()).then_some(0)).into_iter().collect()
    }
}

fn onay_mesaji(komut: AnindaKomut) -> String {
    match komut {
        AnindaKomut::SesAc => "Ses açıldı.".into(),
        AnindaKomut::SesKis => "Ses kısıldı.".into(),
        AnindaKomut::SesSustur => "Sessize alındı.".into(),
        AnindaKomut::MedyaOynatDuraklat => "Oynat/duraklat uygulandı.".into(),
        AnindaKomut::MedyaDurdur => "Oynatma durduruldu.".into(),
        AnindaKomut::MedyaBaslat => "Oynatma başlatıldı.".into(),
        AnindaKomut::MedyaSonraki => "Sonraki şarkıya geçildi.".into(),
        AnindaKomut::MedyaOnceki => "Önceki şarkıya geçildi.".into(),
        AnindaKomut::EkraniKilitle => "Ekran kilitlendi.".into(),
        AnindaKomut::MasaustuGoster => "Masaüstü gösteriliyor.".into(),
        AnindaKomut::EkranGoruntusu => "Ekran görüntüsü aracı açıldı.".into(),
        AnindaKomut::UygulamaAc(ad) => format!("{ad} açılıyor…"),
        AnindaKomut::UrlAc(ad, _) => format!("{ad} açılıyor…"),
        AnindaKomut::TarayicidaAc(tarayici, ad, _) => format!("{tarayici} ile {ad} açılıyor…"),
    }
}

/// Varsayilan ses cikisinin "sessiz" durumu; testte sahtesi verilir.
#[cfg(any(windows, test))]
trait Sessizlik {
    fn sessiz_mi(&self) -> Option<bool>;
    fn ayarla(&self, sessiz: bool) -> bool;
}

/// Ac-kapa tusu gibi tersine cevirmez: istenen durumdaysa dokunmaz.
#[cfg(any(windows, test))]
fn sessizligi_getir(ses: &dyn Sessizlik, sessiz: bool) -> bool {
    ses.sessiz_mi() == Some(sessiz) || ses.ayarla(sessiz)
}

/// `false`: uygulama bu bilgisayarda bulunamadi, istek bilinen yoldan surmeli.
#[cfg(windows)]
fn calistir(komut: AnindaKomut) -> bool {
    win::calistir(komut)
}

#[cfg(windows)]
pub(crate) fn adres_ac(url: &str) {
    win::kabuk_ac(url);
}

#[cfg(target_os = "macos")]
pub(crate) fn adres_ac(url: &str) {
    let _ = std::process::Command::new("open").arg(url).status();
}

#[cfg(all(not(windows), not(target_os = "macos")))]
pub(crate) fn adres_ac(_url: &str) {}

#[cfg(target_os = "macos")]
fn calistir(komut: AnindaKomut) -> bool {
    use std::process::Command;
    match komut {
        AnindaKomut::SesAc => {
            let _ = Command::new("osascript")
                .args(["-e", "set volume output muted false"])
                .args(["-e", "set volume output volume ((output volume of (get volume settings)) + 15)"])
                .status();
        }
        AnindaKomut::SesKis => {
            let _ = Command::new("osascript")
                .args(["-e", "set volume output volume ((output volume of (get volume settings)) - 15)"])
                .status();
        }
        AnindaKomut::SesSustur => {
            let _ = Command::new("osascript")
                .args(["-e", "set volume output muted true"])
                .status();
        }
        AnindaKomut::EkraniKilitle => {
            let _ = Command::new("pmset").arg("displaysleepnow").status();
        }
        AnindaKomut::UygulamaAc(ad) => {
            let mac_ad = match ad {
                "Not Defteri" => "TextEdit",
                "Hesap Makinesi" => "Calculator",
                "VS Code" => "Visual Studio Code",
                "Chrome" => "Google Chrome",
                "Edge" => "Microsoft Edge",
                diger => diger,
            };
            let _ = Command::new("open").args(["-a", mac_ad]).status();
        }
        AnindaKomut::UrlAc(_, url) => {
            let _ = Command::new("open").arg(url).status();
        }
        AnindaKomut::TarayicidaAc(ad, _, url) => {
            let mac_ad = match ad {
                "Chrome" => "Google Chrome",
                "Edge" => "Microsoft Edge",
                diger => diger,
            };
            return Command::new("open").args(["-a", mac_ad, url]).status().is_ok_and(|s| s.success());
        }
        AnindaKomut::MedyaOynatDuraklat
        | AnindaKomut::MedyaDurdur
        | AnindaKomut::MedyaBaslat
        | AnindaKomut::MedyaSonraki
        | AnindaKomut::MedyaOnceki
        | AnindaKomut::MasaustuGoster
        | AnindaKomut::EkranGoruntusu => {}
    }
    true
}

#[cfg(all(not(windows), not(target_os = "macos")))]
fn calistir(_komut: AnindaKomut) -> bool {
    true
}

#[cfg(windows)]
mod win {
    use super::{medya_sec, sessizligi_getir, AnindaKomut, Medya, Sessizlik};
    use std::os::windows::process::CommandExt;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};
    use windows::core::{w, PCWSTR};
    use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
    use windows::Win32::Media::Audio::{eConsole, eRender, IMMDeviceEnumerator, MMDeviceEnumerator};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_APARTMENTTHREADED,
        COINIT_DISABLE_OLE1DDE, COINIT_MULTITHREADED,
    };

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const KEYEVENTF_KEYUP: u32 = 0x0002;

    const VK_LWIN: u8 = 0x5B;
    const VK_LSHIFT: u8 = 0xA0;
    const VK_D: u8 = 0x44;
    const VK_S: u8 = 0x53;

    const VK_VOLUME_DOWN: u8 = 0xAE;
    const VK_VOLUME_UP: u8 = 0xAF;
    const VK_MEDIA_NEXT_TRACK: u8 = 0xB0;
    const VK_MEDIA_PREV_TRACK: u8 = 0xB1;
    const VK_MEDIA_PLAY_PAUSE: u8 = 0xB3;

    #[link(name = "user32")]
    extern "system" {
        fn keybd_event(b_vk: u8, b_scan: u8, dw_flags: u32, dw_extra_info: usize);
        fn LockWorkStation() -> i32;
    }

    #[link(name = "shell32")]
    extern "system" {
        fn ShellExecuteW(
            hwnd: *mut std::ffi::c_void,
            islem: PCWSTR,
            dosya: PCWSTR,
            arguman: PCWSTR,
            dizin: PCWSTR,
            goster: i32,
        ) -> isize;
    }

    #[link(name = "advapi32")]
    extern "system" {
        fn RegGetValueW(
            kok: isize,
            anahtar: PCWSTR,
            deger: PCWSTR,
            bayrak: u32,
            tur: *mut u32,
            veri: *mut std::ffi::c_void,
            boy: *mut u32,
        ) -> i32;
    }

    fn genis(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }

    /// Sabit ya da dogrulanmis adresi kabuk komut satiri kurmadan acar. Tarayicinin
    /// acilmasi cubugu bekletmesin diye kendi parcaciginda calisir.
    pub(super) fn kabuk_ac(hedef: &str) {
        const SW_SHOWNORMAL: i32 = 1;
        let hedef = genis(hedef);
        let _ = std::thread::Builder::new().name("adres-ac".into()).spawn(move || unsafe {
            let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).is_ok();
            let bos = PCWSTR::null();
            ShellExecuteW(std::ptr::null_mut(), w!("open"), PCWSTR(hedef.as_ptr()), bos, bos, SW_SHOWNORMAL);
            if com {
                CoUninitialize();
            }
        });
    }

    /// Bu ad bir adres protokolu olarak kayitli mi? Kayitsizsa Windows magaza sorusu cikarir.
    fn protokol_var(ad: &str) -> bool {
        const HKEY_CLASSES_ROOT: isize = 0x8000_0000_u32 as i32 as isize;
        const RRF_RT_REG_SZ: u32 = 2;
        let ad = genis(ad);
        let yok = std::ptr::null_mut();
        unsafe {
            RegGetValueW(
                HKEY_CLASSES_ROOT,
                PCWSTR(ad.as_ptr()),
                w!("URL Protocol"),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                yok,
                std::ptr::null_mut(),
            ) == 0
        }
    }

    /// Programin "App Paths" kaydindaki tam yolu. Calisma dizini ve PATH aranmaz.
    pub(super) fn app_path(exe: &str) -> Option<PathBuf> {
        const RRF_RT_REG_SZ: u32 = 2;
        let anahtar = genis(&format!(r"Software\Microsoft\Windows\CurrentVersion\App Paths\{exe}"));
        // HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE
        [0x8000_0001_u32, 0x8000_0002].iter().find_map(|k| {
            let mut veri = [0u16; 1024];
            let mut boy = std::mem::size_of_val(&veri) as u32;
            let r = unsafe {
                RegGetValueW(
                    *k as i32 as isize,
                    PCWSTR(anahtar.as_ptr()),
                    PCWSTR::null(),
                    RRF_RT_REG_SZ,
                    std::ptr::null_mut(),
                    veri.as_mut_ptr().cast(),
                    &mut boy,
                )
            };
            if r != 0 {
                return None;
            }
            let son = veri.iter().position(|c| *c == 0)?;
            kayitli_yol(&String::from_utf16(&veri[..son]).ok()?, exe).filter(|p| p.is_file())
        })
    }

    /// Kayittaki deger yalniz istenen programin mutlak yoluysa kabul edilir.
    pub(super) fn kayitli_yol(deger: &str, exe: &str) -> Option<PathBuf> {
        let p = PathBuf::from(deger.trim().trim_matches('"'));
        (p.is_absolute() && p.file_name()?.to_str()?.eq_ignore_ascii_case(exe)).then_some(p)
    }

    /// System32 icindeki program; ayni adli baska dosya calismaz.
    pub(super) fn sistem_exe(ad: &str) -> Option<PathBuf> {
        let mut veri = [0u16; 260];
        let n = unsafe { windows::Win32::System::SystemInformation::GetSystemDirectoryW(Some(&mut veri)) } as usize;
        let dizin = veri.get(..n).filter(|d| !d.is_empty())?;
        Some(PathBuf::from(String::from_utf16(dizin).ok()?).join(ad)).filter(|p| p.is_file())
    }

    /// Tam yoldan, kabuk olmadan baslatir. `false`: baslatilamadi.
    fn exe_baslat(program: &Path, arglar: &[&str]) -> bool {
        Command::new(program)
            .args(arglar)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .is_ok()
    }

    fn tarayici_ac(ad: &str, url: Option<&str>) -> bool {
        let exe = match ad {
            "Chrome" => "chrome.exe",
            "Opera" => "opera.exe",
            "Edge" => "msedge.exe",
            _ => return false,
        };
        app_path(exe).is_some_and(|p| exe_baslat(&p, url.as_slice()))
    }

    /// Protokol kayitliysa acar.
    fn protokol_ac(ad: &str, hedef: &str) -> bool {
        let var = protokol_var(ad);
        if var {
            kabuk_ac(hedef);
        }
        var
    }

    fn vscode_ac() -> bool {
        [("LOCALAPPDATA", r"Programs\Microsoft VS Code\Code.exe"), ("ProgramFiles", r"Microsoft VS Code\Code.exe")]
            .iter()
            .filter_map(|(d, y)| std::env::var_os(d).map(|d| Path::new(&d).join(y)))
            .find(|p| p.is_file())
            .is_some_and(|p| exe_baslat(&p, &[]))
    }

    fn tus_bas(vk: u8) {
        unsafe {
            keybd_event(vk, 0, 0, ortak::EVENT_TAG);
            keybd_event(vk, 0, KEYEVENTF_KEYUP, ortak::EVENT_TAG);
        }
    }

    fn kisayol_bas(tuslar: &[u8]) {
        unsafe {
            for &vk in tuslar {
                keybd_event(vk, 0, 0, ortak::EVENT_TAG);
            }
            for &vk in tuslar.iter().rev() {
                keybd_event(vk, 0, KEYEVENTF_KEYUP, ortak::EVENT_TAG);
            }
        }
    }

    impl Sessizlik for IAudioEndpointVolume {
        fn sessiz_mi(&self) -> Option<bool> {
            unsafe { self.GetMute() }.ok().map(|b| b.as_bool())
        }
        fn ayarla(&self, sessiz: bool) -> bool {
            unsafe { self.SetMute(sessiz, std::ptr::null()) }.is_ok()
        }
    }

    /// Varsayilan ses cikisi uzerinde calisir; aygit yoksa `None`.
    pub(super) fn ses_cikisi<T>(is: impl FnOnce(&IAudioEndpointVolume) -> T) -> Option<T> {
        unsafe {
            // Parcacik baska kipte acilmissa hata doner ama COM kullanilabilir.
            let com = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
            let ses = CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL)
                .and_then(|e| e.GetDefaultAudioEndpoint(eRender, eConsole))
                .and_then(|a| a.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None));
            // Arayuz, COM kapanmadan birakilir.
            let sonuc = ses.ok().map(|s| is(&s));
            if com {
                CoUninitialize();
            }
            sonuc
        }
    }

    fn sessiz_yap(sessiz: bool) -> bool {
        ses_cikisi(|s| sessizligi_getir(s, sessiz)).unwrap_or(false)
    }

    /// `None`: Windows'un medya denetimine ulasilamadi.
    pub(super) fn medya(durdur: bool) -> Option<Medya> {
        use windows::Media::Control::{
            GlobalSystemMediaTransportControlsSessionManager as Yonetici,
            GlobalSystemMediaTransportControlsSessionPlaybackStatus as Durum,
        };
        let yap = move || -> windows::core::Result<Medya> {
            let y = Yonetici::RequestAsync()?.get()?;
            let oturumlar: Vec<_> = y.GetSessions()?.into_iter().collect();
            let calan: Vec<bool> = oturumlar
                .iter()
                .map(|o| o.GetPlaybackInfo().and_then(|b| b.PlaybackStatus()).is_ok_and(|d| d == Durum::Playing))
                .collect();
            if !durdur && calan.contains(&true) {
                return Ok(Medya::ZatenCaliyor);
            }
            let etkin = y.GetCurrentSession().ok().and_then(|e| oturumlar.iter().position(|o| *o == e));
            let mut oldu = false;
            for i in medya_sec(durdur, &calan, etkin) {
                let is = if durdur { oturumlar[i].TryPauseAsync()? } else { oturumlar[i].TryPlayAsync()? };
                oldu |= is.get()?;
            }
            Ok(if oldu { Medya::Oldu } else { Medya::Yok })
        };
        // Yanit vermeyen oynatici cubugu bekletmesin.
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("medya".into())
            .spawn(move || {
                let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
                let _ = tx.send(yap().ok());
                if com {
                    unsafe { CoUninitialize() };
                }
            })
            .ok()?;
        rx.recv_timeout(std::time::Duration::from_secs(3)).ok().flatten()
    }

    /// Acik Spotify'i yonlu komutla duraklatir ya da surdurur; zaten o haldeyse ya da kapaliysa `false`.
    pub(super) fn spotify(durdur: bool) -> bool {
        use ortak::Desktop;
        use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{SendMessageTimeoutW, SMTO_ABORTIFHUNG, WM_APPCOMMAND};
        const PLAY: isize = 46;
        const PAUSE: isize = 47;
        let Ok(pencereler) = ogeler::WinDesktop::new().windows() else { return false };
        let exe = crate::pencere_duzen::exeler("Spotify");
        let Some(p) = pencereler.into_iter().find(|p| exe.contains(&p.exe.as_str()) && !p.title.is_empty()) else { return false };
        // Calarken baslik "Sanatçı - Şarkı", dururken "Spotify Premium" ya da "Spotify Free" olur.
        if p.title.contains(" - ") != durdur {
            return false;
        }
        let (h, komut) = (HWND(p.hwnd as *mut _), if durdur { PAUSE } else { PLAY });
        let r = unsafe { SendMessageTimeoutW(h, WM_APPCOMMAND, WPARAM(p.hwnd as usize), LPARAM(komut << 16), SMTO_ABORTIFHUNG, 1000, None) };
        r.0 != 0
    }

    pub(super) fn calistir(komut: AnindaKomut) -> bool {
        match komut {
            AnindaKomut::SesAc => {
                let _ = sessiz_yap(false);
                for _ in 0..3 {
                    tus_bas(VK_VOLUME_UP);
                }
            }
            AnindaKomut::SesKis => {
                for _ in 0..3 {
                    tus_bas(VK_VOLUME_DOWN);
                }
            }
            AnindaKomut::SesSustur => return sessiz_yap(true),
            AnindaKomut::MedyaOynatDuraklat => tus_bas(VK_MEDIA_PLAY_PAUSE),
            AnindaKomut::MedyaDurdur | AnindaKomut::MedyaBaslat => return medya(komut == AnindaKomut::MedyaDurdur) == Some(Medya::Oldu),
            AnindaKomut::MedyaSonraki => tus_bas(VK_MEDIA_NEXT_TRACK),
            AnindaKomut::MedyaOnceki => tus_bas(VK_MEDIA_PREV_TRACK),
            AnindaKomut::EkraniKilitle => unsafe {
                let _ = LockWorkStation();
            },
            AnindaKomut::MasaustuGoster => kisayol_bas(&[VK_LWIN, VK_D]),
            AnindaKomut::EkranGoruntusu => kisayol_bas(&[VK_LWIN, VK_LSHIFT, VK_S]),
            AnindaKomut::UygulamaAc(ad) => return uygulama_ac(ad),
            AnindaKomut::UrlAc(_, url) => kabuk_ac(url),
            AnindaKomut::TarayicidaAc(tarayici, _, url) => return tarayici_ac(tarayici, Some(url)),
        }
        true
    }

    fn uygulama_ac(ad: &str) -> bool {
        match ad {
            "WhatsApp" => protokol_ac("whatsapp", "whatsapp:"),
            "Spotify" => protokol_ac("spotify", "spotify:"),
            "Steam" => protokol_ac("steam", "steam://open/main"),
            "Claude" => protokol_ac("claude", "claude:"),
            "Chrome" | "Opera" => tarayici_ac(ad, None),
            "Edge" => tarayici_ac(ad, None) || protokol_ac("microsoft-edge", "microsoft-edge:"),
            "Discord" => {
                let guncelleyici = std::env::var_os("LOCALAPPDATA").map(|d| Path::new(&d).join(r"Discord\Update.exe"));
                guncelleyici.is_some_and(|p| p.is_file() && exe_baslat(&p, &["--processStart", "Discord.exe"]))
                    || protokol_ac("discord", "discord:")
            }
            "Riot Client" => {
                let exe = Path::new(r"C:\Riot Games\Riot Client\RiotClientServices.exe");
                exe.is_file() && exe_baslat(exe, &[])
            }
            "Not Defteri" => sistem_exe("notepad.exe").is_some_and(|p| exe_baslat(&p, &[])),
            "Hesap Makinesi" => sistem_exe("calc.exe").is_some_and(|p| exe_baslat(&p, &[])),
            "VS Code" => vscode_ac(),
            "Antigravity" => {
                let Some(yerel) = std::env::var_os("LOCALAPPDATA") else { return false };
                let exe = Path::new(&yerel).join(r"Programs\antigravity\Antigravity.exe");
                exe.is_file() && exe_baslat(&exe, &[])
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn medya_ve_ses_komutlari() {
        for s in ["sesi aç", "SESİ ARTTIR!", "Sesi artır.", "sesi yükselt?", "Ses aç,"] {
            assert_eq!(sinifla(s), Some(AnindaKomut::SesAc), "input: {s}");
        }
        for s in ["sesi kıs", "Sesi Azalt.", "SESİ DÜŞÜR!", "ses kıs;"] {
            assert_eq!(sinifla(s), Some(AnindaKomut::SesKis), "input: {s}");
        }
        for s in ["sesi kapat", "Sustur!", "sessize al.", "Sesi kes:"] {
            assert_eq!(sinifla(s), Some(AnindaKomut::SesSustur), "input: {s}");
        }
        for s in ["müziği durdur", "Şarkıyı durdur.", "MÜZİĞİ DURAKLAT!", "videoyu duraklat", "Çalan videoyu durdur."] {
            assert_eq!(sinifla(s), Some(AnindaKomut::MedyaDurdur), "input: {s}");
        }
        for s in ["müziği başlat", "şarkıyı başlat?", "videoyu devam ettir"] {
            assert_eq!(sinifla(s), Some(AnindaKomut::MedyaBaslat), "input: {s}");
        }
        assert_eq!(sinifla("oynat duraklat"), Some(AnindaKomut::MedyaOynatDuraklat));
        for s in ["sonraki şarkı", "Şarkıyı geç!", "sıradaki şarkı.", "Sonraki parça"] {
            assert_eq!(sinifla(s), Some(AnindaKomut::MedyaSonraki), "input: {s}");
        }
        for s in ["önceki şarkı", "Önceki parça!"] {
            assert_eq!(sinifla(s), Some(AnindaKomut::MedyaOnceki), "input: {s}");
        }
    }

    #[test]
    fn duran_muzik_durdur_denince_baslamaz() {
        assert!(medya_sec(true, &[false, false], Some(0)).is_empty());
        assert_eq!(medya_sec(true, &[true, false, true], Some(1)), [0, 2]);
        assert!(medya_sec(false, &[false, true], Some(0)).is_empty());
        assert_eq!(medya_sec(false, &[false, false], Some(1)), [1]);
        assert_eq!(medya_sec(false, &[false], None), [0]);
        assert!(medya_sec(false, &[], None).is_empty());
    }

    #[test]
    fn baska_sey_calarken_spotify_baslatilmaz() {
        assert!(!spotify_denensin(false, Some(Medya::ZatenCaliyor)) && !spotify_denensin(false, Some(Medya::Oldu)));
        assert!(spotify_denensin(false, Some(Medya::Yok)) && spotify_denensin(false, None));
        assert!(spotify_denensin(true, Some(Medya::Oldu)));
    }

    /// Yoksa acik pencere bulunamaz, "X'i açıp ..." ikinci bir ornek baslatir.
    #[test]
    fn onden_acilan_her_uygulamanin_program_dosyasi_bilinir() {
        for (ad, _) in okunuslar().into_iter().filter(|(a, _)| !takma_adlar(a).is_empty()) {
            assert!(!pencere_duzen::exeler(ad).is_empty(), "{ad}");
        }
    }

    /// Yalniz okur: hicbir oynaticiya dokunmaz.
    #[test]
    #[ignore]
    #[cfg(windows)]
    fn canli_medya_denetimi_okunur() {
        let y = windows::Media::Control::GlobalSystemMediaTransportControlsSessionManager::RequestAsync().unwrap().get().unwrap();
        println!("oynatici: {}", y.GetSessions().unwrap().Size().unwrap());
    }

    /// Gercek ses aygitina dokunmaz.
    struct SahteSes(std::cell::Cell<bool>, std::cell::Cell<u32>);
    impl Sessizlik for SahteSes {
        fn sessiz_mi(&self) -> Option<bool> {
            Some(self.0.get())
        }
        fn ayarla(&self, sessiz: bool) -> bool {
            self.0.set(sessiz);
            self.1.set(self.1.get() + 1);
            true
        }
    }

    #[test]
    fn sesi_kapat_ac_kapa_gibi_davranmaz() {
        for once in [false, true] {
            for istenen in [false, true] {
                let s = SahteSes(once.into(), 0.into());
                assert!(sessizligi_getir(&s, istenen) && sessizligi_getir(&s, istenen));
                assert_eq!((s.0.get(), s.1.get()), (istenen, u32::from(once != istenen)));
            }
        }
    }

    /// Yalniz okur; ses durumunu degistirmez.
    #[test]
    #[cfg(windows)]
    #[ignore = "gercek ses aygiti ister"]
    fn canli_sessizlik_okunur() {
        assert!(win::ses_cikisi(|s| s.sessiz_mi()).flatten().is_some());
    }

    #[test]
    fn sistem_komutlari() {
        for s in ["ekranı kilitle", "Bilgisayarı kilitle.", "OTURUMU KİLİTLE!"] {
            assert_eq!(sinifla(s), Some(AnindaKomut::EkraniKilitle), "input: {s}");
        }
        for s in ["masaüstünü göster", "Masaüstüne dön."] {
            assert_eq!(sinifla(s), Some(AnindaKomut::MasaustuGoster), "input: {s}");
        }
        for s in ["ekran görüntüsü al", "SS al!", "ss al."] {
            assert_eq!(sinifla(s), Some(AnindaKomut::EkranGoruntusu), "input: {s}");
        }
    }

    #[test]
    fn uygulama_ve_url_komutlari() {
        for s in ["whatsapp aç", "WhatsAppı aç.", "whatsapp ı aç!", "WhatsApp'ı aç", "WhatsApp’ı aç."] {
            assert_eq!(sinifla(s), Some(AnindaKomut::UygulamaAc("WhatsApp")), "input: {s}");
        }
        for s in ["chrome aç", "Chromeu aç", "Google Chrome aç!"] {
            assert_eq!(sinifla(s), Some(AnindaKomut::UygulamaAc("Chrome")), "input: {s}");
        }
        for s in ["opera aç", "Operayı aç."] {
            assert_eq!(sinifla(s), Some(AnindaKomut::UygulamaAc("Opera")), "input: {s}");
        }
        assert_eq!(sinifla("Edge aç!"), Some(AnindaKomut::UygulamaAc("Edge")));
        for s in ["spotify aç", "Spotifyı aç."] {
            assert_eq!(sinifla(s), Some(AnindaKomut::UygulamaAc("Spotify")), "input: {s}");
        }
        for s in ["discord aç", "Discordu aç!"] {
            assert_eq!(sinifla(s), Some(AnindaKomut::UygulamaAc("Discord")), "input: {s}");
        }
        for s in ["steam aç", "Steamı aç."] {
            assert_eq!(sinifla(s), Some(AnindaKomut::UygulamaAc("Steam")), "input: {s}");
        }
        for s in ["lol aç", "LoLu aç!", "riot aç", "Riot Games aç.", "League of Legends aç"] {
            assert_eq!(sinifla(s), Some(AnindaKomut::UygulamaAc("Riot Client")), "input: {s}");
        }
        for s in ["not defteri aç", "Not defterini aç.", "Notepad aç!"] {
            assert_eq!(sinifla(s), Some(AnindaKomut::UygulamaAc("Not Defteri")), "input: {s}");
        }
        for s in ["hesap makinesi aç", "Hesap makinesini aç.", "calc aç"] {
            assert_eq!(sinifla(s), Some(AnindaKomut::UygulamaAc("Hesap Makinesi")), "input: {s}");
        }
        for s in ["vs code aç", "Visual Studio Code aç!"] {
            assert_eq!(sinifla(s), Some(AnindaKomut::UygulamaAc("VS Code")), "input: {s}");
        }
        for s in ["youtube aç", "YouTubeu aç", "YouTubeyi aç."] {
            assert_eq!(
                sinifla(s),
                Some(AnindaKomut::UrlAc("YouTube", "https://www.youtube.com")),
                "input: {s}"
            );
        }
        assert_eq!(
            sinifla("Gmail aç."),
            Some(AnindaKomut::UrlAc("Gmail", "https://mail.google.com"))
        );
        assert_eq!(
            sinifla("GitHub aç!"),
            Some(AnindaKomut::UrlAc("GitHub", "https://github.com"))
        );
    }

    #[test]
    fn onden_acilacak_uygulama() {
        for (m, ad) in [
            ("WhatsApp'ı açıp Ahmet'e yaz ki yarın geliyorum", "WhatsApp"),
            ("whatsapp'ta Ahmet'e doğum günü mesajı yaz", "WhatsApp"),
            ("Ahmet'e WhatsApp'tan güzel bir özür yaz", "WhatsApp"),
            ("Not Defteri'ne alışveriş listesi yaz", "Not Defteri"),
            ("Spotify'ı aç ve lofi çal", "Spotify"),
            ("lütfen chrome'u açıp hava durumuna gir", "Chrome"),
            ("excel'i açıp yeni tablo oluştur", "Excel"),
        ] {
            assert_eq!(onden_acilacak(m), Some(ad), "{m}");
        }
        for m in [
            "WhatsApp nedir", "WhatsApp'ı açma", "WhatsApp'ta Ahmet'e yazma", "WhatsApp'ı kapat", "WhatsApp'ı sil",
            "excel'de toplama nasıl yapılır", "youtube'u açıp lofi ara", "github.com'u açıp giriş yap", "terminali açıp dir yaz",
            "python kurup aç", "wordpress'i açıp yaz", "Ahmet'e selam yaz", "yarın WhatsApp'ı açıp yaz", "WhatsApp'ı açar mı bu bilgisayar?",
            "", "aç",
        ] {
            assert_eq!(onden_acilacak(m), None, "{m}");
        }
    }

    #[test]
    fn sesli_acma_iptali_mesaj_iceriginden_ayrilir() {
        for m in ["Spotify’ı aç… yok, vazgeç.", "Discord'u aç vazgeçtim", "Steam aç iptal et", "Chrome'u aç, boş ver"] {
            assert!(acmaktan_vazgecti(m), "{m}");
            assert_eq!(onden_acilacak(m), None, "{m}");
        }
        for m in ["Spotify'ı aç", "WhatsApp'tan Ali'ye vazgeçtim yaz", "Not defterine yaz vazgeçtim",
                  "Spotify'ı aç ve Vazgeçtim çal", "İptal et", "Chrome'u aç, yok Discord'u aç"] {
            assert!(!acmaktan_vazgecti(m), "{m}");
        }
    }

    #[test]
    fn konusurken_yalniz_tek_pencereli_uygulama_acilir() {
        for (m, ad) in [
            ("Spotify'ı aç", "Spotify"),
            ("Spotify'ı aç ve lofi çal", "Spotify"),
            ("WhatsApp'tan Ahmet'e yaz", "WhatsApp"),
            ("WhatsApp'ta Ahmet'e bugün geç kalacağım yaz", "WhatsApp"),
            ("Discord'u aç.", "Discord"),
            ("WhatsApp'tan Ahmet'e sunum hazır yaz", "WhatsApp"),
        ] {
            assert_eq!(konusurken_acilacak(m), Some(ad), "{m}");
            assert!(crate::pencere_duzen::exeler(ad).iter().next().is_some(), "{ad}: acik penceresi taninmali");
        }
        for m in [
            // Ikinci pencere acar ya da Ctrl basiliyken soru sorar.
            "Chrome'u aç", "Not Defteri'ne liste yaz", "excel'i açıp yeni tablo oluştur",
            // Ondeki pencereyle ilgili.
            "WhatsApp'tan Ahmet'e bunu gönder", "WhatsApp'tan şunları Ahmet'e yaz", "WhatsApp'ta Ahmet'e ekrandakini yaz",
            "WhatsApp'tan Ahmet'e seçili metni gönder", "WhatsApp'tan bu resmi Ahmet'e at",
            "WhatsApp'tan Ahmet'e bunlardan ilkini gönder", "WhatsApp'tan Ahmet'e seçtiklerimi gönder", "WhatsApp'tan Ahmet'e bununla ilgili yaz",
            "WhatsApp'tan Ahmet'e şundaki yazıyı gönder", "WhatsApp'tan Ahmet'e burdaki yazıyı gönder",
            // Sonraya kalan is.
            "WhatsApp'tan Ahmet'e yaz diye hatırlat",
            // Vazgecilmis, olumsuz, soru, kapatma, yarim.
            "Spotify'ı aç yok vazgeç", "Spotify'ı açma", "Spotify nedir", "Spotify'ı kapat", "Spotify", "yarın WhatsApp'ı açıp yaz", "",
        ] {
            assert_eq!(konusurken_acilacak(m), None, "{m}");
        }
    }

    #[test]
    fn normal_cumleler_eslesmez() {
        for s in [
            "",
            "   ",
            "...",
            "bugün hava nasıl?",
            "WhatsApp'tan anneme mesaj gönder",
            "YouTube'da kedi videosu ara",
            "Chrome'da yeni sekme aç ve github'a gir",
            "sesi yüzde elliye ayarla",
            "sonraki şarkı ne çalacak",
            "not defterine alışveriş listesi yaz",
            "ekranı kilitlemeden önce kaydet",
        ] {
            assert_eq!(sinifla(s), None, "eslesmemeliydi: {s}");
        }
    }

    #[test]
    fn kayitlardaki_istekler_modele_gitmez() {
        use AnindaKomut::{UrlAc, UygulamaAc};
        let youtube = UrlAc("YouTube", "https://www.youtube.com");
        for (s, k) in [
            ("claudeyi aç", UygulamaAc("Claude")),
            ("Claude'u açar mısın?", UygulamaAc("Claude")),
            ("YouTube'u açsana.", youtube),
            ("lütfen YouTube’u açabilir misin", youtube),
            ("YouTube'a gir", youtube),
            ("whatsapı aç", UygulamaAc("WhatsApp")),
            ("Vatsabı aç!", UygulamaAc("WhatsApp")),
            ("Batsabı aç!", UygulamaAc("WhatsApp")),
            ("WhatsApp, Aç,", UygulamaAc("WhatsApp")),
            ("WhatsApp'a gir.", UygulamaAc("WhatsApp")),
            ("lolü aç", UygulamaAc("Riot Client")),
            ("League of Legends'ı aç", UygulamaAc("Riot Client")),
            ("Riot Games'e gir", UygulamaAc("Riot Client")),
            ("riot games e girsene", UygulamaAc("Riot Client")),
            ("Steam'i başlat", UygulamaAc("Steam")),
            ("VS Code'u aç", UygulamaAc("VS Code")),
            ("not defterini başlatır mısın", UygulamaAc("Not Defteri")),
            ("Antigravity'yi aç", UygulamaAc("Antigravity")),
        ] {
            assert_eq!(coz(s), Some(Istek::Komut(k)), "input: {s}");
        }
        assert_eq!(coz("www.feyyaz.tv"), Some(Istek::Site("https://www.feyyaz.tv".into())));
        for s in ["sesim geliyor mu?", "Alo, sesim geliyor mu", "Beni duyuyor musun?", "sesimi duyuyor musun"] {
            assert_eq!(coz(s), Some(Istek::Duyuyorum), "input: {s}");
        }
    }

    #[test]
    fn engel_varken_hicbir_sey_acilmaz_ve_tasinmaz() {
        for s in ["Edge'i aç", "YouTube'u aç", "www.feyyaz.tv", "Chrome'u sola yasla", "pencereleri yan yana diz", "ekranı kilitle", "masaüstünü göster", "ekran görüntüsü al"] {
            assert_eq!(dene_calistir(s, Some("engel")).as_deref(), Some("engel"), "input: {s}");
        }
        assert!(!engellenir(&coz("sesi kıs").unwrap()));
        assert_ne!(dene_calistir("sesim geliyor mu", Some("engel")).as_deref(), Some("engel"));
        assert_eq!(dene_calistir("youtube'u açma", Some("engel")), None);
    }

    #[test]
    fn tarayicida_bilinen_site_acilir() {
        let k = |t, a, u| Some(AnindaKomut::TarayicidaAc(t, a, u));
        let yt = "https://www.youtube.com";
        for s in [
            "Chrome'u aç ve YouTube'a gir", "chrome'u aç, youtube'a gir.", "Chrome’u açıp YouTube’a gir", "lütfen google chrome'u aç ve youtube'u aç",
            "krom aç yutuba gir", "Chrome'u aç sonra YouTube'a gir", "Chrome'u açıp YouTube'a girer misin?", "chrome'u aç ve youtube'a girsene",
        ] {
            assert_eq!(sinifla(s), k("Chrome", "YouTube", yt), "{s}");
            assert_eq!(dene_calistir(s, Some("engel")).as_deref(), Some("engel"), "{s}");
        }
        assert_eq!(sinifla("Edge'i açıp GitHub'a gir"), k("Edge", "GitHub", "https://github.com"));
        assert_eq!(sinifla("operayı aç ve gmail'i aç"), k("Opera", "Gmail", "https://mail.google.com"));
        assert!(acmaktan_vazgecti("Chrome'u aç ve YouTube'a gir, vazgeç"));
        for s in [
            "chrome'u aç ve youtube'a girme", "chrome'u açma youtube'a gir", "chrome'u aç ve youtube'a gir lofi ara", "chrome'u aç ve youtube'a gir, vazgeç",
            "chrome'u aç ve bankama gir", "chrome'u aç ve evil.com'a gir", "chrome'u aç ve spotify'ı aç", "spotify'ı aç ve youtube'a gir",
            "yarın chrome'u aç ve youtube'a gir", "chrome'u kapat ve youtube'a gir", "neden chrome'u açıp youtube'a gir", "chrome'u açıp açıp youtube'a gir",
            "chrome'u aç ve gir", "chrome'u aç ve", "chrome'u aç ve youtube'u gir",
        ] {
            assert_eq!(sinifla(s), None, "{s}");
        }
    }

    /// Hicbir sey baslatmaz.
    #[test]
    #[cfg(windows)]
    fn program_yollari_yalniz_mutlak_ve_dogru_adla_kabul_edilir() {
        for d in [r"C:\Program Files\Google\Chrome\Application\chrome.exe", "\"C:\\x y\\Chrome.EXE\""] {
            assert!(win::kayitli_yol(d, "chrome.exe").is_some(), "{d}");
        }
        for d in ["", "chrome.exe", r".\chrome.exe", r"C:\x\cmd.exe", r"C:\x\chrome.exe --bayrak", r"C:\x\chrome.exe\"] {
            // Sondaki egik cizgi ayni dosya adidir; varligi `app_path` icinde ayrica bakilir.
            assert_eq!(win::kayitli_yol(d, "chrome.exe").is_some(), d.ends_with('\\'), "{d}");
        }
        assert!(win::app_path("ajan-olmayan-program.exe").is_none());
        assert!(win::sistem_exe("cmd.exe").is_some_and(|p| p.is_absolute()));
        assert!(win::sistem_exe("ajan-olmayan-program.exe").is_none());
    }

    #[test]
    fn olumsuz_fiilsiz_ve_cok_isli_cumleler_calismaz() {
        for s in [
            "youtube'u açma",
            "YouTube'u açma!",
            "whatsapp'ı sakın açma",
            "youtube'u açmasana",
            "youtube'u açmaz mısın",
            "WhatsApp'a girme",
            "youtube",
            "WhatsApp",
            "claude",
            "aç",
            "gir",
            "açar mısın",
            "YouTube'u aç ve kedi videosu ara",
            "WhatsApp'ı aç, anneme yaz",
            "youtube'u aç github'ı aç",
            "chrome ve spotify aç",
            "Chrome'u kapat, YouTube'u aç",
            "YouTube'u aç deme",
            "neden youtube'u açar mısın",
            "youtube'u kim açtı",
            "youtube'dan aç",
            "youtube'da aç",
            "youtube'a aç",
            "chrome'u gir",
            "whatsapptaki dosyayı aç",
            "watsonu aç",
            "claudette'i aç",
            "loliyi aç",
            "sesim geliyor mu acaba yoksa mikrofon bozuk mu",
            "sesim gelmiyor mu",
            "müziğin sesi geliyor mu",
            "onu duyuyor musun",
        ] {
            assert_eq!(coz(s), None, "eslesmemeliydi: {s}");
        }
        assert_eq!(coz(&format!("{} youtube aç", "lütfen ".repeat(100))), None);
    }

    #[test]
    fn ayristiricinin_acmalari_golgelenmez() {
        for s in ["Notion aç", "ayarları aç", "terminal aç", "github.com aç", "open spotify", "Paint'i aç"] {
            assert_eq!(coz(s), None, "input: {s}");
            assert_ne!(Parser::new().parse(s, 0), Parsed::NotInstant, "input: {s}");
        }
    }

    #[test]
    fn alan_adi_adrese_cevrilir() {
        for (s, u) in [
            ("www.feyyaz.tv", "https://www.feyyaz.tv"),
            ("github.com", "https://github.com"),
            (" GitHub.com. ", "https://github.com"),
            ("https://github.com/", "https://github.com"),
            ("http://ornek.com.tr", "http://ornek.com.tr"),
            ("e-devlet.gov.tr", "https://e-devlet.gov.tr"),
            ("www.x.com", "https://www.x.com"),
            ("https://claude.ai", "https://claude.ai"),
            ("www.ornek.app", "https://www.ornek.app"),
        ] {
            assert_eq!(alan_adi(s).as_deref(), Some(u), "input: {s}");
        }
    }

    #[test]
    fn dosya_ve_supheli_adresler_acilmaz() {
        for s in [
            "", ".", "com", "www", "rapor.md", "a.exe", "x.py", "not.txt", "y.zip", "z.com", "command.com", "logo.ai",
            "Safari.app", "node.js", "main.rs", "yedek.sh", "www.a.exe", "https://a.exe", "https://a.bat/",
            "file://github.com", "ftp://github.com", "javascript:alert.com", "ms-settings://a.com", "192.168.1.1",
            "github.com:8080", "ali@github.com", "https://ali@github.com", "github.com/a/b", "github.com?x=1",
            "github.com&calc.com", "github.com|calc.com", "\"github.com", "^github.com", "%PATH%.com",
            "\\\\sunucu.com", "a..com", ".github.com", "-a.com", "a-.com", "a_b.com", "xn--gthub-n4a.com",
            "şeker.com", "gіthub.com", "github.com aç kapat", "github.com bak", "github.com\ncalc.com", "3.14",
            "v1.2", "saat 12.30", "https://", "https:///github.com", "localhost",
        ] {
            assert_eq!(alan_adi(s), None, "acilmamaliydi: {s}");
        }
        let uzun = format!("{}.com", "a".repeat(64));
        assert_eq!(alan_adi(&uzun), None);
    }

    #[test]
    fn her_kayitli_ad_kendisini_acar() {
        for (k, adlar) in ACILANLAR {
            for a in *adlar {
                assert_eq!(*a, fold(a), "katlanmis yazilmali: {a}");
                assert_eq!(sinifla(&format!("{a} aç")), Some(*k), "{a}");
            }
        }
    }

    #[test]
    fn selamli_ve_ek_takma_adli_acma_komutlari() {
        for (s, k) in [
            ("Abi, WhatsApp aç", AnindaKomut::UygulamaAc("WhatsApp")),
            ("WhatsApp, Aç,", AnindaKomut::UygulamaAc("WhatsApp")),
            ("Şimdi SolidWorks aç.", AnindaKomut::UygulamaAc("SolidWorks")),
            ("WP'yi aç", AnindaKomut::UygulamaAc("WhatsApp")),
            ("Obsidian'ı aç", AnindaKomut::UygulamaAc("Obsidian")),
            ("LoL'ü aç", AnindaKomut::UygulamaAc("Riot Client")),
        ] {
            assert_eq!(sinifla(s), Some(k), "input: {s}");
        }
    }

    #[test]
    fn onay_mesajlari_kisa_ve_turkce() {
        assert_eq!(onay_mesaji(AnindaKomut::SesAc), "Ses açıldı.");
        assert_eq!(onay_mesaji(AnindaKomut::MedyaSonraki), "Sonraki şarkıya geçildi.");
        assert_eq!(onay_mesaji(AnindaKomut::UygulamaAc("WhatsApp")), "WhatsApp açılıyor…");
        assert_eq!(
            onay_mesaji(AnindaKomut::UrlAc("YouTube", "https://www.youtube.com")),
            "YouTube açılıyor…"
        );
    }
}

#[cfg(test)]
mod sinav;
