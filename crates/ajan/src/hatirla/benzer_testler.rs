use super::benzer::{self, ayni, coz};
use super::*;

/// `bul`un dosyasiz hali: `kayit` hatirlaniyorken `soz` onu bulur mu?
fn eslesir(kayit: &str, soz: &str) -> bool {
    let k = anahtar(ricadan(kayit));
    assert!(uygun_istek(ricadan(kayit)), "kayit saklanamaz: {kayit}");
    aranan(soz).is_some_and(|a| a == k || benzer::tek(&a, [k.as_str()].into_iter()).is_some())
}

const OLMALI: &[(&str, &[&str])] = &[
    (
        "matematik sayfasını aç",
        &[
            "Matematik sayfasını aç.", "matematik sayfası aç", "matematik sayfasını açar mısın", "matematik sayfasını açar mısın?", "matematik sayfasını açsana", "matematik sayfasını açabilir misin", "matematik sayfasını açabilir misiniz?",
            "bana matematik sayfasını aç", "bana bir matematik sayfası aç", "lütfen matematik sayfasını aç", "matematik sayfasını aç lütfen", "kanki matematik sayfasını aç", "matematik sayfasını aç kanki", "hadi matematik sayfasını aç",
            "hadi kanki bana matematik sayfasını açsana ya", "matematik sayfasını aç ya", "matematik sayfasını bi aç", "şu matematik sayfasını aç", "aç matematik sayfasını", "açsana matematik sayfasını", "matematik sayfasına gir",
            "matematik sayfasına git", "matematik sayfasını göster", "matematik sayfasına girer misin", "matematik sayfasına gider misin?", "matematik sayfasını gösterir misin", "bana matematik sayfasını göster", "matematiğin sayfasını aç",
            "matematik sayfasını açın", "matematik sayfasını hemen aç", "matematik sayfasını lütfen açar mısın?", "matematik sayfasını aç bakalım", "matematik sayfasını açar mısın lütfen?", "ya matematik sayfasını aç",
        ],
    ),
    ("Matematik dersine gir", &["matematik dersini aç", "matematik dersi aç", "matematik dersine git", "matematik dersine girsene", "matematik dersini göster", "gir matematik dersine", "matematik derse gir"]),
    (
        "youtube'da kedi videosu ara",
        &["kedi videosu ara youtube'da", "kedi videosunu youtube'da ara", "YouTube'da kedi videosu arar mısın?", "youtubeda kedi videosu ara", "youtube'da kedi videosu arasana", "youtube'da bana bir kedi videosu ara", "lütfen youtube'da kedi videosu arayabilir misin?", "ara youtube'da kedi videosunu"],
    ),
    ("youtube aç", &["youtube'u aç", "youtube'a gir", "youtube'a git", "youtubeye gir", "youtube'u açar mısın?", "hadi youtube'a girsene", "aç youtube'u", "aç youtube", "Youtube'yi aç"]),
    ("haberler sayfasına git", &["haberler sayfasını aç", "haberler sayfasına gir", "haberlerin sayfasını aç"]),
    ("kitap listesini göster", &["kitap listesini aç", "kitap listesini göstersene", "kitabın listesini göster", "kitap listesini gösterir misin?", "bana kitap listesini göster"]),
    ("kırmızı düğmeye tıkla", &["kırmızı düğmeye tıklar mısın?", "kırmızı düğmeye tıklasana", "tıkla kırmızı düğmeye", "lütfen kırmızı düğmeye tıkla"]),
    ("sesi aç", &["sesi açar mısın?", "sesi açsana", "aç sesi", "hadi sesi aç"]),
    ("tarkan şarkısı çal", &["tarkan şarkısını çal", "bana bir tarkan şarkısı çal", "tarkan şarkısını çalar mısın?", "Tarkan'ın şarkısını çal", "çal tarkan şarkısını"]),
    ("Ahmet'e videoyu göster", &["videoyu Ahmet'e göster", "Ahmet'e videoyu göstersene", "videoyu Ahmet'e gösterir misin?"]),
    ("okul sitesine gir matematik sayfasını aç", &["okul sitesine girip matematik sayfasını aç", "okul sitesine gir ve matematik sayfasını aç", "okul sitesini aç matematik sayfasına gir"]),
    ("şehir haritasını aç", &["şehrin haritasını aç", "şehir haritasına git", "şehir haritası aç"]),
    ("türkü dinle", &["türküyü dinle", "bir türkü dinle"]),
];

const OLMAMALI: &[(&str, &[&str])] = &[
    (
        "matematik sayfasını aç",
        &[
            "fizik sayfasını aç", "matematik sınav sayfasını aç", "matematik sayfasını açma", "matematik sayfasını açmaz mısın", "matematik sayfasını açmasana", "matematik sayfasını kapat", "matematik sayfasını kapatır mısın",
            "matematik sayfasını açtın mı", "matematik sayfasını açar mı", "matematik sayfasını aç?", "matematik sayfasını açıyor musun", "matematik sayfası açık mı", "matematik sayfasını neden aç", "matematik sayfası nerede",
            "ilk matematik sayfasını aç", "son matematik sayfasını aç", "sonraki matematik sayfasını aç", "önceki matematik sayfasını aç", "ikinci matematik sayfasını aç", "2. matematik sayfasını aç", "matematik sayfası 2 aç",
            "matematik sayfası iki aç", "matematik sayfalarını aç", "matematik kitabını aç", "matematikçi sayfasını aç", "matematik sayfasından çık", "matematik sayfasında ara", "matematik sayfasını ara", "matematik sayfasını yenile",
            "sayfa matematiğini aç", "matematik sayfasını Ahmet'e göster", "matematik sayfasındaki videoyu aç", "bu matematik sayfasını aç", "yeni matematik sayfasını aç", "matematik sayfasını yeni sekmede aç", "matematik aç", "sayfayı aç",
            "şu sayfayı aç", "matematik ve fizik sayfasını aç", "matematik sayfasını aç fizik sayfasını aç", "matematik sayfasını aç sesini kıs", "matematik sayfasını açmadan bekle", "matematik sayfası açıldı", "matematik sayfasını açacağım",
            "matematik sayfasını açarsan kızarım", "başka matematik sayfasını aç", "matematik sayfasını aç sonra çık", "geometri sayfasına gir", "matematik sayfasını bugün aç", "matematik sayfasının resmini aç", "matematik değil sayfa aç",
        ],
    ),
    ("Ahmet'e resmi göster", &["Ahmet'i resme göster", "Ahmet'ten resmi göster", "Ahmet'i göster", "Mehmet'e resmi göster", "Ahmet'e resim ara", "Ahmet'in resmini göster", "Ahmet'e git"]),
    ("öğretmeni göster", &["öğretmene göster", "öğretmene git", "öğretmenden göster", "öğretmenleri göster"]),
    ("hesap aç", &["hesaba gir", "hesaba git", "hesabı göster", "hesap makinesi aç"]),
    ("sesi aç", &["sese git", "sesi göster", "sesi kıs", "sesi açma", "sessiz aç"]),
    ("ders programını aç", &["program dersini aç", "ders programlama aç", "ders programından çık", "dersi programda aç"]),
    ("videoyu aç", &["videoyu oynat", "videoları aç", "videodan çık", "müziği aç", "videoyu durdur"]),
    ("ankara sayfasından istanbul sayfasına git", &["istanbul sayfasından ankara sayfasına git", "ankara sayfasına git", "istanbul sayfasına git", "ankara sayfasına istanbul sayfasından git"]),
    ("Ali'yi Veli'ye göster", &["Veli'yi Ali'ye göster", "Ali'ye Veli'yi göster"]),
    ("sesini aç videoyu durdur", &["videoyu aç sesini durdur", "videoyu durdur sesini aç"]),
    ("türkü dinle", &["türk dinle", "türküleri dinle", "türkü ara"]),
    ("kanki grubunu aç", &["grubunu aç", "kanka grubunu aç"]),
    ("yasin sayfasını aç", &["yas sayfasını aç"]),
    ("Ayşe sayfasını aç", &["Ayşen'in sayfasını aç", "Ayşenin sayfasını aç"]),
    ("emine sayfasını aç", &["emin sayfasını aç"]),
    ("tarifeyi aç", &["tarifi aç", "tarifleri aç"]),
    ("kafesi aç", &["kafeyi aç"]),
    ("fatura listesi sayfasını aç", &["su fatura listesi sayfasını aç", "şu anki fatura listesi sayfasını aç"]),
    ("ses kanalına gir", &["ses kanalını göster", "ses kanalını aç"]),
    ("Martin sayfasını aç", &["mart sayfasını aç"]),
    ("kanuni ara", &["kanun ara", "kanunu ara"]),
    ("Burçin videosunu aç", &["burç videosunu aç"]),
    ("grubunu göster", &["kanki grubunu göster"]),
    ("bölümünü aç", &["bölüm bir aç", "iki bölümünü aç"]),
    ("youtube'da kedi ara", &["youtube'dan kedi ara", "google'da kedi ara", "youtube'da köpek ara", "youtube'da kedi maması ara", "youtube'da kediler ara", "youtube'u kedi ara", "youtube'da kedi bul"]),
    ("sekmeyi göster", &["sekme aç", "sekmeyi aç"]),
    ("moda dersini aç", &["ders modasını aç", "dersi moda aç"]),
    ("okul sitesine gir matematik sayfasını aç", &["matematik sayfasını aç okul sitesine gir", "okul sitesine gir", "okul sitesine gir fizik sayfasını aç", "okul sitesinde matematik sayfasını aç"]),
    ("derse gir", &["derse göster", "dersten çık", "derslere gir"]),
];

#[test]
fn tablo() {
    let mut hata = vec![];
    let mut n = [0; 2];
    for (k, (t, beklenen)) in [(OLMALI, true), (OLMAMALI, false)].into_iter().enumerate() {
        for (kayit, sozler) in t {
            for s in *sozler {
                n[k] += 1;
                if eslesir(kayit, s) != beklenen {
                    hata.push(format!("{beklenen}: {kayit} <> {s} ({:?})", coz(&anahtar(s))));
                }
            }
        }
    }
    println!("{n:?} çift");
    assert!(hata.is_empty(), "\n{}", hata.join("\n"));
    assert!(n[0] >= 75 && n[1] >= 75, "{n:?}");
}

#[test]
fn benzerlik_iki_yonludur() {
    for (t, beklenen) in [(OLMALI, true), (OLMAMALI, false)] {
        for (a, s) in t.iter().flat_map(|(a, s)| s.iter().map(move |s| (a, s))) {
            let (a, s) = (anahtar(&susuz(ricadan(a))), anahtar(&susuz(ricadan(s))));
            if let (Some(x), Some(y)) = (coz(&a), coz(&s)) {
                assert_eq!(ayni(&x, &y), ayni(&y, &x), "{a} <> {s}");
                assert!(ayni(&x, &x) && ayni(&y, &y), "{a} <> {s}");
                assert!(!beklenen || ayni(&x, &y), "{a} <> {s}");
            }
        }
    }
}

const KONULAR: &[&str] = &[
    "matematik", "fizik", "kimya", "biyoloji", "tarih", "coğrafya", "edebiyat", "felsefe", "geometri", "türkçe", "ingilizce", "almanca", "müzik", "resim", "spor", "futbol", "basketbol", "voleybol", "tenis", "satranç", "sinema",
    "tiyatro", "kitap", "dergi", "gazete", "haber", "haberler", "ekonomi", "borsa", "bors", "döviz", "altın", "alt yapı", "petrol", "enerji", "sağlık", "hastane", "eczane", "doktor", "diyet", "yemek", "yemekler", "tarif", "tarife",
    "tatlı", "çorba", "kahve", "çay", "pasta", "post", "posta", "hava", "harita", "trafik", "otobüs", "tren", "uçak", "vapur", "bilet", "otel", "tatil", "deniz", "denizci", "dağ", "orman", "bahçe", "çiçek", "ağaç", "hayvan",
    "kedi", "kediler", "köpek", "kuş", "balık", "bal", "arı", "at", "ada", "adana", "ankara", "istanbul", "izmir", "bursa", "antalya", "kars", "kar", "kara", "karı", "van", "vana", "rize", "ordu", "türk", "türkü", "kurs", "kurşun",
    "yas", "yasin", "emin", "emine", "ali", "aliye", "semih", "semiha", "fatih", "fatiha", "cemil", "cemile", "ayşe", "ayşen", "ahmet", "mehmet", "mert", "merve", "deniz ali", "ali deniz", "okul", "okullar", "öğretmen", "öğrenci",
    "sınav", "sınıf", "ödev", "proje", "program", "programlama", "bilgisayar", "telefon", "tablet", "oyun", "oyuncu", "oyuncak", "film", "dizi", "diz", "belgesel", "çizgi film", "masa", "masal", "mas", "kap", "kapı", "kafe",
    "kafes", "sara", "saray", "ola", "olay", "gelin", "gel gör", "zengin", "metin", "met", "şiir", "roman", "roma", "hikaye", "bilim", "uzay", "ay", "aydın", "güneş", "yıldız", "gezegen", "robot", "kod", "kodlama", "yapay zeka",
    "zeka", "moda", "makyaj", "makine", "motor", "araba", "bisiklet", "çift teker", "çok teker", "tek teker", "vergi", "fatura", "hukuk", "polis", "asker", "askeri", "siyaset", "siyasi", "tarihi", "müze", "sanat", "sanatçı",
];
const YER: &[(&str, &str, &str)] = &[("sayfası", "sayfasını", "sayfasına"), ("dersi", "dersini", "dersine"), ("kanalı", "kanalını", "kanalına"), ("sitesi", "sitesini", "sitesine"), ("bölümü", "bölümünü", "bölümüne"), ("videosu", "videosunu", "videosuna")];

fn bicimler(konu: &str, (yalin, i, e): (&str, &str, &str)) -> Vec<String> {
    let mut v = vec![];
    for (bas, son) in [("", ""), ("lütfen ", ""), ("hadi ", ""), ("bana ", ""), ("kanki ", ""), ("şu ", ""), ("hadi bana bir ", ""), ("", " lütfen"), ("", " kanki"), ("", " ya")] {
        for (ad, f) in [(yalin, "aç"), (i, "aç"), (i, "açsana"), (i, "açar mısın"), (i, "açabilir misin"), (i, "göster"), (i, "gösterir misin"), (e, "gir"), (e, "girsene"), (e, "git"), (e, "gider misin")] {
            v.push(format!("{bas}{konu} {ad} {f}{son}"));
        }
        // "bir aç matematik sayfasını" denmez.
        if !bas.ends_with("bir ") {
            v.push(format!("{bas}aç {konu} {i}{son}"));
            v.push(format!("{bas}gir {konu} {e}{son}"));
        }
    }
    v
}

/// Eki, sirasi, dolgusu degisen her soz bulunur; asil sozcugu degisen hicbiri bulunmaz.
#[test]
fn uretilen_cumleler() {
    let (mut var, mut yok) = (0, 0);
    for (y, yer) in YER.iter().enumerate() {
        let kayitlar: Vec<(&str, String)> = KONULAR.iter().map(|k| (*k, anahtar(&format!("{k} {} aç", yer.1)))).filter(|(_, a)| uygun_istek(a)).collect();
        // Her konu bir yerle denenir, o yerin butun konulariyla karsilastirilir.
        for (konu, asil) in kayitlar.iter().skip(y).step_by(YER.len()) {
            for b in bicimler(konu, *yer) {
                let a = aranan(&b).unwrap_or_else(|| panic!("aranmaz: {b}"));
                // Baska bir kayit da benzeseydi `None` donerdi.
                assert_eq!(benzer::tek(&a, kayitlar.iter().map(|x| x.1.as_str())), Some(asil.as_str()), "{b}");
                var += 1;
                yok += kayitlar.len() - 1;
            }
        }
    }
    println!("{var} eşleşen, {yok} eşleşmeyen çift");
    assert!(var > 15_000 && yok > 3_000_000);
}

/// Asil sozcuk fiilin hemen onundeyken: "kedi ara" / "kediyi ara", ama "kap ara" != "kapı ara".
#[test]
fn nesne_olan_sozcuk_karismaz() {
    let c: Vec<_> = KONULAR.iter().flat_map(|k| ["ara", "çal", "aç", "izle"].map(|f| format!("{k} {f}"))).map(|s| (s.clone(), coz(&anahtar(&s)).unwrap())).collect();
    for (i, (s, x)) in c.iter().enumerate() {
        for (j, (t, y)) in c.iter().enumerate() {
            assert_eq!(ayni(x, y), i == j, "{s} <> {t}");
        }
    }
    for (a, b) in [
        ("kedi ara", "kediyi ara"), ("kitap ara", "kitabı ara"), ("ağaç ara", "ağacı ara"), ("müzik çal", "müziği çal"), ("masa ara", "masayı ara"), ("köpek ara", "köpeği ara"), ("otobüs ara", "otobüsü ara"),
        ("saray ara", "sarayı ara"), ("adres ara", "adresini ara"), ("kafes ara", "kafesini ara"), ("altın ara", "altını ara"), ("kapı ara", "kapıyı ara"), ("resim ara", "resmini ara"), ("spotify aç", "spotify'a gir"),
    ] {
        assert!(eslesir(a, b), "{a} <> {b}");
    }
}

/// Eklenen, silinen ya da degisen her sozcuk ve olumsuz her fiil eslesmeyi bozar.
#[test]
fn ayrinti_degisince_eslesmez() {
    let mut n = 0;
    for konu in KONULAR.iter().filter(|k| uygun_istek(&format!("{k} sayfasını aç"))) {
        let kayit = format!("okul sitesinde {konu} sayfasını aç");
        for s in ["açma", "açmayın", "açmasana", "açmaz mısın", "kapat", "kapatsana", "yenile", "ara", "açtı", "açık", "açmış", "açılsın", "açınca haber ver", "açmayı dene"] {
            assert!(!eslesir(&kayit, &format!("okul sitesinde {konu} sayfasını {s}")), "{kayit} <> {s}");
            n += 1;
        }
        for ek in ["sınav", "yedek", "iki", "ikinci", "son", "ilk", "sonraki", "büyük", "Zeynep", "olmayan", "hariç"] {
            for s in [format!("okul sitesinde {ek} {konu} sayfasını aç"), format!("okul sitesinde {konu} {ek} sayfasını aç"), format!("{ek} okul sitesinde {konu} sayfasını aç"), format!("okul sitesinde {konu} sayfasını {ek} aç")] {
                assert!(!eslesir(&kayit, &s), "{kayit} <> {s}");
                n += 1;
            }
        }
        for s in ["okul sitesinden", "okul sitesine", "okul sitesini", "okulda", "kurum sitesinde", "sitesinde okul", ""] {
            assert!(!eslesir(&kayit, &format!("{s} {konu} sayfasını aç")), "{kayit} <> {s}");
            n += 1;
        }
        assert!(eslesir(&kayit, &format!("{konu} sayfasını okul sitesinde açar mısın?")), "{kayit}");
        assert!(eslesir(&kayit, &format!("okulun sitesinde {konu} sayfasını aç")), "{kayit}");
    }
    println!("{n} bozuk cümle");
}

fn is(istek: &str, exe: &str) -> Is {
    Is { istek: anahtar(istek), partiler: vec![Parti { exe: exe.into(), odak: None, adimlar: vec![Adim::Tus("f5".into())] }], exe: exe.into(), baslik: Some(1), yeni: vec![], cumle: "Açtım.".into() }
}
fn secilen(soz: &str, v: &[Is]) -> Vec<String> {
    sec(&aranan(soz).unwrap(), v.to_vec()).into_iter().map(|x| format!("{} {}", x.istek, x.exe)).collect()
}

#[test]
fn iki_kayda_benzeyen_soz_modele_gider() {
    let mut v = vec![is("matematik dersini aç", "a"), is("fizik dersini aç", "a"), is("matematik dersini aç", "b")];
    assert_eq!(secilen("matematik dersine girsene", &v), ["matematik dersini ac a", "matematik dersini ac b"], "ayni soz iki programda");
    v.push(is("matematik dersine gir", "a"));
    assert!(secilen("matematik dersine git", &v).is_empty(), "iki kayit");
    assert_eq!(secilen("matematik dersine gir", &v), ["matematik dersine gir a"], "aynisi once gelir");
    assert_eq!(secilen("fizik dersine gir", &v), ["fizik dersini ac a"]);
    assert!(secilen("kimya dersine gir", &v).is_empty() && sec("", v).is_empty());
}

#[test]
fn rica_ve_su() {
    for m in ["haberler sayfasını açar mısın?", "haberler sayfasını açabilir misin kanki?"] {
        assert!(aranan(m).is_some(), "{m}");
    }
    for m in ["haberler sayfası açık mı?", "haberler sayfasını aç?", "haberler sayfasını açıyor musun?", "haberler sayfasını kim açar?", "şu sayfayı aç", "şunu açar mısın?", "su faturası sayfasını aç", "şu son haber sayfasını aç", "o haber sayfasını aç"] {
        assert!(aranan(m).is_none(), "{m}");
    }
}

/// Tek harfli adlar ek, ek gibi biten adlar ekli sanilmaz.
#[test]
fn harfler_ve_ek_gibi_biten_adlar() {
    let ayni = |a: &str, b: &str| {
        let (a, b) = (aranan(a).unwrap(), aranan(b).unwrap());
        a == b || benzer::tek(&a, [b.as_str()].into_iter()).is_some()
    };
    for (a, b) in [
        ("Kanal A aç", "Kanal E aç"), ("Sınıf A aç", "Sınıf E aç"), ("Disk A aç", "Disk E aç"), ("Sayfa I aç", "Sayfa U aç"), ("Sayfa I aç", "Sayfa aç"), ("Zoom in aç", "Zoom aç"),
        ("Sign in tıkla", "Sign tıkla"), ("Ajanda ayarlarını aç", "Ajan'da ayarlarını aç"), ("Maliye haberlerini aç", "Mali'ye haberlerini aç"), ("Mardin hava durumunu aç", "Mart hava durumunu aç"),
        ("Benzin fiyatlarını göster", "Benz fiyatlarını göster"), ("Kantin menüsünü aç", "Kant menüsünü aç"),
    ] {
        assert!(!ayni(a, b) && !ayni(b, a), "{a} = {b}");
    }
    for (a, b) in [("Chrome'u aç", "Chrome aç"), ("Zoom'un ayarlarını aç", "Zoom ayarlarını aç"), ("Ajandayı aç", "Ajanda aç"), ("Mardin'in hava durumunu aç", "Mardin hava durumunu aç")] {
        assert!(ayni(a, b) && ayni(b, a), "{a} != {b}");
    }
}

/// Eski surumun yazdigi dosya okunur ve benzer sozle bulunur.
#[test]
fn eski_kayit_dosyasi() {
    let eski = r#"[{"istek":"matematik dersine gir","partiler":[{"exe":"chrome.exe","odak":null,"adimlar":[{"Tikla":[{"rol":"link","ad":5},1]}]}],"exe":"chrome.exe","baslik":7,"yeni":[],"cumle":"Açtım."}]"#;
    let v: Vec<Is> = serde_json::from_str(eski).unwrap();
    assert_eq!(serde_json::to_string(&v).unwrap(), eski, "bicim degismedi");
    assert_eq!(sec(&aranan("bana matematik dersini açar mısın?").unwrap(), v.clone()), v);
}

/// Bozuk ya da garip anahtar cokertmez.
#[test]
fn garip_anahtarlar() {
    let parca = ["ac", "a", "ya", "bir", "misin", "in", "ini", "sini", "acar", "ve", "é", "日本", "kanki", "su", "da", "yi", "gir", ""];
    for a in parca {
        for b in parca {
            for c in parca {
                let s = format!("{a} {b} {c}");
                let _ = benzer::tek(&s, ["ac", "", "日本 ac", s.as_str()].into_iter());
                let _ = (coz(&format!("{a}{b}{c} ac")), coz(&format!("{a}{b} {c}ini gir")));
            }
        }
    }
}

#[test]
fn hizli() {
    let hepsi: Vec<String> = YER.iter().flat_map(|y| KONULAR.iter().map(move |k| anahtar(&format!("{k} {} aç", y.1)))).step_by(3).take(300).collect();
    assert_eq!(hepsi.len(), 300);
    let a = aranan("hadi bana matematik sayfasını açar mısın?").unwrap();
    let en_iyi = (0..20)
        .map(|_| {
            let t = Instant::now();
            assert!(benzer::tek(&a, hepsi.iter().map(String::as_str)).is_some());
            t.elapsed()
        })
        .min()
        .unwrap();
    println!("300 kayıt: {} µs", en_iyi.as_micros());
    // Iyilestirilmemis derlemede de sinirin icinde kalmali.
    assert!(en_iyi < Duration::from_millis(1), "{en_iyi:?}");
}
