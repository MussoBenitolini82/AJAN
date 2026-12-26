//! `/` yazmadan kullanim. Net cumleler burada dogrudan komuta cevrilir; taninmayan cumlede ayni
//! ozellikleri model secer (`KOMUT: /...`) ve secimi `izin` denetler.
use guvenlik::fold;

/// Modelin sectigi komut nasil baslar?
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Izin {
    Dogrudan,
    /// Kullanici once kendi ekraninda onaylar.
    Onay,
    /// Modelin baslatamayacagi ya da bilinmeyen komut.
    Yok,
}

/// Isteme eklenir. Yalniz istek metnine gore secilir; ekran ve arac ciktisi komut baslatamaz.
pub const MODEL_LISTESI: &str = "\
AJAN ÖZELLİKLERİ: <istek> aşağıdakilerden biriyle tam karşılanıyorsa araç çağırma, ekrana bakma; cevabın yalnız tek satır olsun: KOMUT: /ad değer
/kasa <soru>: kullanıcının kendi notları, sınav tarihleri, projeleri ve kararları hakkında soru
/sabah: bugünün özeti (sınavlar, hatırlatıcılar, yarım işler)
/calis <ders adı> <soru sayısı>: ders dosyasını bulup sınav gibi soru sorar; /calis tekrar: eski yanlışlar
/ders: bilgisayarda çalan dersi/videoyu dinleyip yazıya döker; /ders bitir: bitirip not çıkarır
/bekle indirme bitince haber ver | /bekle <program> kapanınca uyut | /bekle render bitince kapat (eylem: haber ver, uyut, kapat)
/izle hata: ekranı izler, hata çıkınca söyler; /izle <koşul>: öndeki pencerede koşul olunca haber verir (stok gelince, fiyat 500 altına inince); /izle birak
/hatirlat <25 dk | 2 saat | 18:30> <mesaj>; /hatirlat: listeler; /hatirlat sil <no>
/not <metin>: not dosyasına ekler
/ciz <ölçülü parça tarifi>: SolidWorks'te parça çizer; son çizimi değiştirir (ölçüleri kullanıcının dediği gibi yaz): /ciz ortasına 8 mm delik aç | /ciz köşelere 6 mm delik, kenardan 10 | /ciz kalınlığını 15 yap ve köşeleri 5 yuvarla | /ciz geri al | /ciz STL olarak kaydet
/ciz <adım>: SolidWorks'te tek temel adım, yalnız istek SolidWorks içinse ve şu kalıplardan biriyse: yeni parça aç | yeni montaj aç | yeni teknik resim aç | ön düzlemi seç | ön düzlemde sketch aç | çizgi aracını seç (daire, dikdörtgen, yay) | sketch'i bitir
/ara <konu>: bilgisayardaki dosya ve notlarda arar; /ac <no>: bulunan dosyayı açar
/oku: ekrandaki yazıyı metne çevirir
/cevir, /ozetle, /acikla: yalnız SEÇİLİ metin için
/sayfa <adres>, /youtube <adres>: istekte adresi yazan sayfayı ya da videoyu özetler
/rutin <ad>: kayıtlı rutini başlatır; /panolar: kopyalama geçmişi
/ayarlar: Ajan'ın kendi ayarları (Windows ayarları değil); /gecmis: Ajan'a daha önce yazılanlar; /tema koyu | /tema acik: yalnız Ajan'ın kendi rengi istenirse (pencere, Windows ya da başka program için değil)
/duzenle sor <indirilenler | masaüstü | belgeler | resimler | tam yol>: klasördeki dosyaları türüne göre alt klasörlere ayırır
/gorsel png <dosya>, /gorsel jpg <dosya>, /gorsel kucult <dosya> <genişlik>: görsel dosyasını dönüştürür ya da küçültür
/duzelt <yönerge>: SEÇİLİ yazıyı yönergeye göre yeniden yazıp yerine koyar (kibar, resmi, kısa, hatasız...)
/zamanla <her gün 9:00 | her cuma 18:00 | hafta içi 8:30 | yarın 9:00 | her 2 saatte bir> <iş>: işi o zamanda yapar; /zamanla: listeler
/ogret: kullanıcının yaptığı işi izleyip öğrenir; /ogret liste; /ogret yap <ad>: öğrenilen işi tekrarlar
/toplu pdf <klasör | secili>: PDF birleştirir; /toplu ad tarih <klasör>: tarihe göre adlandırır; /toplu tasi <pdf|zip|resim> <klasör> -> <klasör>; /toplu resim kucult 1280 <klasör>; /toplu geri
/tablo: ekrandaki tabloyu, listeyi ya da faturayı Excel dosyasına aktarır; /tablo kirp: ekrandan seçilen bölgeyi
/bakim (değer yazma): bilgisayar neden yavaş; /bakim disk C: : diski ne dolduruyor; /bakim temizle: eski geçici dosyalar
/sekmeler: tarayıcıda açık sekmeleri listeler
/tarayici: Ajan'ın kendi ayrı tarayıcı penceresini açar (değer yazma); /tarayici kapat
/ses-ayari: Ajan'ın sesli komutları kullanıcının sesine göre ayarlaması (bilgisayarın ses düzeyi değil)
/sistem: ısınma, sıcaklık, işlemci, bellek, pil; /vram: ekran kartı belleği; /vram bosalt: boşaltır
Biri tam uymuyorsa bu listeyi yok say, işi her zamanki gibi yap.
";

pub fn izin(komut: &str, istek: &str) -> Izin {
    let (ad, arg) = komut.split_once(char::is_whitespace).map_or((komut, ""), |(a, b)| (a, b.trim()));
    let f = fold(arg);
    let ilk = f.split(' ').next().unwrap_or_default();
    match ad {
        "/kasa" | "/ara" | "/not" | "/ciz" if f.is_empty() => Izin::Yok,
        // Yerelde cozulen `/ciz` sormadan cizer; modelin ekledigi olcu once gosterilir.
        "/ciz" if !crate::solidworks::sayilari_istekte(arg, istek) => Izin::Onay,
        // Bunlar arguman almaz; taninmayan komut yeniden modele giderdi.
        "/sabah" | "/sistem" | "/oku" | "/cevir" | "/ozetle" | "/acikla" | "/ayarlar" | "/gecmis" | "/sekmeler" if !f.is_empty() => Izin::Yok,
        "/kasa" | "/ara" | "/not" | "/ciz" | "/sabah" | "/sistem" | "/oku" | "/cevir" | "/ozetle" | "/acikla" => Izin::Dogrudan,
        // Mikrofonu acar: model secerse kullanici once onaylar.
        "/ses-ayari" if f.is_empty() => Izin::Onay,
        "/ayarlar" | "/gecmis" | "/tema" | "/sekmeler" => Izin::Dogrudan,
        "/tarayici" if f.is_empty() => Izin::Dogrudan,
        // Kapatmak yarim doldurulmus formu siler.
        "/tarayici" => Izin::Onay,
        // Tasimadan once planini gosterip kendisi sorar.
        "/duzenle" if ilk == "sor" => Izin::Dogrudan,
        // Hepsi dokunmadan once planini gosterip kendisi sorar.
        "/toplu" if f.is_empty() => Izin::Yok,
        "/tablo" if !yol_istekte(arg, istek) => Izin::Onay,
        "/toplu" | "/duzelt" | "/tablo" | "/bakim" => Izin::Dogrudan,
        "/zamanla" if f.is_empty() => Izin::Dogrudan,
        "/ogret" if ilk == "liste" => Izin::Dogrudan,
        "/zamanla" | "/ogret" => Izin::Onay,
        "/gorsel" if f.is_empty() => Izin::Yok,
        "/gorsel" => Izin::Onay,
        "/calis" if ilk == "sil" => Izin::Onay,
        // Dosya yolu kullanicinin sozunden degilse baska yerden gelmistir; icerigi modele gider.
        "/calis" if !yol_istekte(arg, istek) => Izin::Onay,
        "/calis" => Izin::Dogrudan,
        // `/hatirlat /hatirlat temizle`: ic onek sonradan soyulur, silme gizlenmesin.
        "/hatirlat" if f.starts_with('/') => Izin::Yok,
        "/hatirlat" if matches!(ilk, "sil" | "iptal" | "temizle") => Izin::Onay,
        "/hatirlat" => Izin::Dogrudan,
        "/vram" | "/panolar" if f.is_empty() => Izin::Dogrudan,
        "/bekle" if ["uyut", "uyku", "kapat"].iter().any(|e| f.split(|c: char| !c.is_alphanumeric()).any(|k| k.starts_with(e))) => Izin::Onay,
        "/bekle" | "/izle" => Izin::Dogrudan,
        // Adresi kullanici yazmadiysa baska yerden gelmistir.
        "/sayfa" | "/youtube" if f.is_empty() => Izin::Yok,
        "/sayfa" | "/youtube" if adres_istekte(arg, istek) => Izin::Dogrudan,
        "/sayfa" | "/youtube" | "/ders" | "/vram" | "/rutin" | "/ac" | "/panolar" => Izin::Onay,
        _ => Izin::Yok,
    }
}

/// Adres istekte tam olarak yaziyor mu? "not.com.tr" yazildiysa "not.com" o adres degildir.
fn adres_istekte(adres: &str, istek: &str) -> bool {
    istek.match_indices(adres).any(|(i, _)| {
        let mut sonra = istek[i + adres.len()..].chars();
        let bitti = match sonra.next() {
            Some('.' | '!' | '?' | ':' | ';') => sonra.next().is_none_or(char::is_whitespace),
            c => c.is_none_or(|c| c.is_whitespace() || "'’\"”),".contains(c)),
        };
        bitti && !istek[..i].ends_with(|c: char| c.is_alphanumeric() || "-_./?=&%#@:".contains(c))
    })
}

/// Ders adi ya da kullanicinin kendi yazdigi yol.
fn yol_istekte(arg: &str, istek: &str) -> bool {
    let duz = |s: &str| fold(&s.replace('\\', "/"));
    let yol = match arg.strip_prefix('"') {
        Some(k) => k.split('"').next().unwrap_or_default(),
        None => arg.trim_end_matches(|c: char| c.is_ascii_digit() || c == ' '),
    };
    !yol.contains(['/', '\\', ':']) || duz(istek).contains(&duz(yol))
}

/// Sozcugun ozgun yazimi ve sade hali.
struct Soz<'a> {
    ham: &'a str,
    sade: String,
}

fn ayir(metin: &str) -> Vec<Soz<'_>> {
    let mut v: Vec<Soz> = metin.split_whitespace().map(|h| {
        let ham = h.trim_end_matches(['.', ',', '!', '?', ';', '…']);
        Soz { ham, sade: fold(ham).replace('’', "'") }
    }).filter(|s| !s.ham.is_empty()).collect();
    let bos = |s: &Soz| matches!(s.sade.as_str(), "lutfen" | "ajan" | "hadi" | "haydi" | "bana" | "simdi" | "hey");
    while v.first().is_some_and(bos) {
        v.remove(0);
    }
    while v.last().is_some_and(|s| bos(s) || matches!(s.sade.as_str(), "misin" | "musun")) {
        v.pop();
    }
    // "çevirir misin" -> "çevir"
    if let Some(s) = v.last_mut() {
        for (uzun, kisa) in [
            ("hatirlatir", "hatirlat"), ("cevirir", "cevir"), ("cizer", "ciz"), ("ozetler", "ozetle"), ("aciklar", "acikla"),
            ("bulur", "bul"), ("alir", "al"), ("dinler", "dinle"), ("verir", "ver"), ("gosterir", "goster"), ("okur", "oku"),
            ("duzenler", "duzenle"), ("toparlar", "toparla"), ("kucultur", "kucult"), ("yapar", "yap"), ("acar", "ac"), ("kapatir", "kapat"),
        ] {
            if s.sade == uzun {
                s.sade = kisa.into();
            }
        }
    }
    v
}

fn ham(v: &[Soz]) -> String {
    v.iter().map(|s| s.ham).collect::<Vec<_>>().join(" ")
}

/// "yirmi beş dakika sonra" -> "25 dakika sonra", "bir buçuk saat sonra" -> "90 dakika sonra": cok sozcuklu ya da
/// kesirli sure yanlis okunmasin ("yirmi beş" -> 5). Zaten rakamsa None.
fn sureyi_rakamla(metin: &str) -> Option<String> {
    let ham: Vec<&str> = metin.split_whitespace().collect();
    let s: Vec<String> = ham.iter().map(|w| fold(w)).collect();
    let i = (1..s.len().saturating_sub(1)).find(|i| {
        matches!(s[*i].as_str(), "dakika" | "dk" | "saat" | "saniye" | "sn") && s[i + 1].trim_end_matches(',') == "sonra"
    })?;
    let deger = |w: &str| -> Option<(u32, u32)> {
        const BIR: [&str; 9] = ["bir", "iki", "uc", "dort", "bes", "alti", "yedi", "sekiz", "dokuz"];
        const ON: [&str; 9] = ["on", "yirmi", "otuz", "kirk", "elli", "altmis", "yetmis", "seksen", "doksan"];
        if let Some(k) = BIR.iter().position(|x| *x == w) {
            return Some((k as u32 + 1, 1));
        }
        if let Some(k) = ON.iter().position(|x| *x == w) {
            return Some((k as u32 * 10 + 10, 10));
        }
        w.parse::<u32>().ok().filter(|k| (1..=999).contains(k)).map(|k| (k, if k < 10 { 1 } else { 1000 }))
    };
    let mut j = i;
    let bucuk = s[j - 1] == "bucuk";
    j -= bucuk as usize;
    // Sagdan sola: birlik, onluk, yuz.
    let (mut toplam, mut basamak) = (0, 0);
    let mut kesir = false;
    while j > 0 {
        let w = s[j - 1].as_str();
        if w == "yuz" && basamak < 100 {
            let kat = j.checked_sub(2).and_then(|k| deger(&s[k])).filter(|(k, b)| *b == 1 && *k > 1);
            toplam += 100 * kat.map_or(1, |(k, _)| k);
            j -= 1 + kat.is_some() as usize;
            break;
        }
        if let (0, false, Some((a, b))) = (basamak, bucuk, w.split_once([',', '.'])) {
            // "2,5 saat"
            toplam = a.parse::<u32>().ok().filter(|a| *a < 100 && b == "5")?;
            (kesir, j) = (true, j - 1);
            break;
        }
        let Some((k, b)) = deger(w).filter(|(_, b)| *b > basamak && (basamak == 0 || *b == 10)) else { break };
        (toplam, basamak, j) = (toplam + k, b, j - 1);
    }
    let yarimli = bucuk || kesir;
    let rakam = |w: &str| w.bytes().all(|b| b.is_ascii_digit());
    if toplam == 0 || !yarimli && i - j == 1 && rakam(&s[j]) {
        return None;
    }
    // "beş on dakika": yaklasik soylenmis, buyugu alinir.
    if j > 0 && !rakam(&s[j - 1]) && deger(&s[j - 1]).is_some() {
        j -= 1;
    }
    let (n, birim) = match (yarimli, s[i].as_str()) {
        (false, _) => (toplam, ham[i]),
        (true, "saat") => (toplam * 60 + 30, "dakika"),
        (true, "dakika" | "dk") => (toplam * 60 + 30, "saniye"),
        _ => return None,
    };
    Some([&ham[..j], &[n.to_string().as_str(), birim], &ham[i + 1..]].concat().join(" "))
}

/// Cumle net bir ozellik istegiyse karsiligi olan komut.
pub fn komut(metin: &str) -> Option<String> {
    let metin = metin.trim();
    if metin.starts_with('/') || metin.contains('\n') || metin.chars().count() > 300 {
        return None;
    }
    if let Some(k) = not_al(metin).or_else(|| crate::ses_ayar::cumle(metin)) {
        return Some(k);
    }
    if let Some(m) = sureyi_rakamla(metin) {
        return crate::zamanla::cumle(&m).or_else(|| komut(&m));
    }
    let v = ayir(metin);
    let s: Vec<&str> = v.iter().map(|x| x.sade.as_str()).collect();
    if let Some(k) = sabit(&s.join(" ").replace("ajan'in ", "ajanin ")).or_else(|| canli_ekran(&s)) {
        return Some(k.into());
    }
    hatirlat(&v, &s).or_else(|| bekle(&s)).or_else(|| crate::gozcu::cumle(metin)).or_else(|| kasa(&v, &s, metin)).or_else(|| ciz(&v, &s, metin)).or_else(|| ara(&v, &s)).or_else(|| duzenle(&v, &s)).or_else(|| gorsel(metin))
        .or_else(|| crate::ogret::cumle(metin)).or_else(|| crate::yazi_duzelt::cumle(metin)).or_else(|| crate::toplu::cumle(metin))
        .or_else(|| crate::tablo::cumle(metin)).or_else(|| crate::bakim::cumle(metin)).or_else(|| {
        match s[..] {
            [_, .., "baslat"] if v.len() == 3 && matches!(s[1], "rutinini" | "rutini") => Some(format!("/rutin {}", v[0].ham)),
            _ => None,
        }
    })
}

fn sabit(t: &str) -> Option<&'static str> {
    Some(match t {
        "bugun ne var" | "bugun neler var" | "bugun ne yapacagim" | "bugun ne yapmam lazim" | "bugun ne yapmaliyim" | "gunun ozeti"
        | "sabah ozeti" | "sabah ozetini goster" | "sabah ozetini ver" | "sabah ozetini oku" | "gunluk ozet" | "gunun ozetini ver" => "/sabah",
        "bu dersi dinle" | "dersi dinle" | "bu dersi dinle not cikar" | "bu dersi dinle not al" | "bu dersi dinle ve not cikar"
        | "bu dersi dinle ve not al" | "dersi dinle not cikar" | "dersi dinle ve not cikar" | "dersi dinle ve not al" | "dersi dinle not al"
        | "ders dinlemeyi baslat" | "ders dinlemeye basla" | "bu dersi yaziya dok" | "dersi yaziya dok" | "bu videoyu dinle not cikar"
        | "bu videoyu dinle ve not cikar" | "bu videoyu yaziya dok" => "/ders",
        "ders bitti" | "dersi bitir" | "ders dinlemeyi bitir" | "ders bitti not cikar" | "ders bitti notu cikar" => "/ders bitir",
        "ders dinlemeyi iptal et" | "dersi iptal et" => "/ders iptal",
        "sunu cevir" | "bunu cevir" | "secili metni cevir" | "seciliyi cevir" | "sectigimi cevir" | "secili yaziyi cevir" => "/cevir",
        "secili metni ozetle" | "seciliyi ozetle" | "sectigimi ozetle" | "secili yaziyi ozetle" => "/ozetle",
        "secili metni acikla" | "seciliyi acikla" | "sectigimi acikla" | "secili yaziyi acikla" => "/acikla",
        "ekrandaki yaziyi oku" | "ekrandaki metni oku" | "ekrani oku" | "ekrandaki yazilari oku" => "/oku",
        "bilgisayarin durumu" | "bilgisayarin durumu nasil" | "bilgisayarimin durumu nasil" | "sistem durumu" | "bilgisayar isindi mi"
        | "sistem durumunu goster" | "bilgisayar kac derece" => "/sistem",
        "ekran kartinin durumu" | "ekran karti durumu" | "ekran karti bellegi ne kadar dolu" => "/vram",
        "ekran kartini bosalt" | "ekran karti bellegini bosalt" | "vrami bosalt" | "vram bosalt" => "/vram bosalt",
        "sesli not al" | "sesli not kaydet" => "/sesnot",
        "pano gecmisi" | "pano gecmisini goster" | "pano gecmisini ac" | "kopyalama gecmisi" | "kopyalama gecmisini goster"
        | "son kopyaladiklarim" | "son kopyaladiklarimi goster" => "/panolar",
        "hatirlaticilarim" | "hatirlaticilarimi goster" | "hatirlaticilari goster" | "hatirlaticilarim neler" => "/hatirlat",
        "son notlarim" | "son notlarimi goster" => "/not",
        "ayarlarini ac" | "ayarlarini goster" | "ajanin ayarlarini ac" | "ajanin ayarlarini goster" | "ajan ayarlarini ac" => "/ayarlar",
        "gecmisi ac" | "gecmisi goster" | "gecmisimi goster" | "gecmisini ac" | "gecmisini goster" | "komut gecmisi" | "komut gecmisini goster"
        | "daha once ne yazdim" | "onceden ne yazdim" => "/gecmis",
        "temayi degistir" | "temani degistir" => "/tema",
        "koyu tema" | "koyu temaya gec" | "koyu tema yap" | "temani koyu yap" | "karanlik temaya gec" | "karanlik tema" => "/tema koyu",
        "acik tema" | "acik temaya gec" | "acik tema yap" | "temani acik yap" | "aydinlik temaya gec" | "aydinlik tema" => "/tema acik",
        "sohbet modunu kapat" | "sohbet modundan cik" | "sesli sohbeti kapat" | "sesli sohbeti bitir" | "canli konusmayi kapat" | "canli konusmayi bitir"
        | "canli konusmayi durdur" | "surekli konusmayi kapat" | "surekli konusmayi bitir" | "live kapat" | "live'i kapat" => "/sohbet kapat",
        "sohbet modunu ac" | "sesli sohbeti baslat" | "sesli sohbet baslat"
        | "canli konusmayi ac" | "canli konusmayi baslat" | "canli konusma ac" | "canli konusalim" | "live ac" | "live'i ac" | "surekli konusmayi ac" | "surekli konusma ac" => "/sohbet ac",
        "sesli cevabi ac" | "sesli cevap ver" | "cevaplari sesli soyle" => "/seslicevap ac",
        "sesli cevabi kapat" | "sesli cevap verme" | "cevaplari sesli soyleme" => "/seslicevap kapat",
        "sohbeti temizle" | "yeni sohbet" | "yeni sohbet baslat" | "konusmayi temizle" => "/yenisohbet",
        "kopyaladigimi ozetle" | "panoyu ozetle" | "panodaki metni ozetle" => "/pano",
        "goster moduna gec" | "gosterme moduna gec" => "/goster",
        "yap moduna gec" | "yapma moduna gec" => "/yap",
        "acik sekmelerim" | "acik sekmeleri goster" | "acik sekmelerimi goster" | "sekmeleri listele" | "sekmelerimi listele" => "/sekmeler",
        // "Ajan" sozcugu bastan atilir: "Ajan tarayıcısını aç".
        "tarayicisini ac" | "ajanin tarayicisini ac" | "kendi tarayicini ac" | "tarayicisini goster" => "/tarayici",
        "tarayicisini kapat" | "ajanin tarayicisini kapat" | "kendi tarayicini kapat" => "/tarayici kapat",
        "neler yaptin" | "son yaptiklarin" | "son yaptiklarini goster" | "bugun neler yaptin" => "/zaman",
        "son duzenlemeyi geri al" | "klasor duzenlemeyi geri al" | "klasor duzenlemesini geri al" => "/geri",
        "dosyalarimi indeksle" | "dosyalari indeksle" | "arama kaydini yenile" => "/indeksle",
        "ekrandan bolge sec" | "ekrandan bir bolge sec" | "ekrandan yer sec" => "/kirp",
        "becerilerim" | "becerilerini goster" | "becerilerimi goster" => "/beceri",
        "hizini olc" => "/hiz",
        "son ogrendigini unut" | "ogrendigini unut" => "/ogrenilen unut",
        "ogrendiklerin" | "ogrendiklerini goster" | "ogrendiklerini listele" | "neler ogrendin" => "/ogrenilen",
        "ogrendigin her seyi unut" | "ogrendiklerinin hepsini unut" => "/ogrenilen temizle",
        "ajani kapat" | "ajan'i kapat" | "ajandan cik" | "ajan'dan cik" | "kendini kapat" | "programi kapat ajan" => "/cikis",
        "ekrana gore dinlemeyi ac" | "ekrana gore dinleme ac" | "ekrana gore dinlemeyi baslat" | "ekrana gore dinle" | "ekrana bakarak dinle" => "/ekranagore ac",
        "ekrana gore dinlemeyi kapat" | "ekrana gore dinleme kapat" | "ekrana gore dinlemeyi durdur" | "ekrana gore dinlemeyi birak" => "/ekranagore kapat",
        "ekrana gore dinleme acik mi" => "/ekranagore",
        "neyi bekliyorsun" | "beklemeleri goster" => "/bekle",
        _ => return None,
    })
}

/// "canlı ekranı kapat", "ekran takibini durdur", "ekranı izlemeyi bırakır mısın": kullanici ekran izlemeyi boyle de anlatir.
fn canli_ekran(s: &[&str]) -> Option<&'static str> {
    let s = s.strip_suffix(&["artik"]).unwrap_or(s);
    let (son, bas) = s.split_last()?;
    let ekran = |w: &str| matches!(w, "ekran" | "ekrani" | "ekranimi" | "ekranima" | "ekrana");
    let izleme = |w: &str| matches!(w, "izleme" | "izlemeyi" | "takip" | "takibi" | "takibini" | "bakmayi");
    let konu = !bas.is_empty() && bas.len() <= 3
        && bas.iter().all(|w| *w == "canli" || ekran(w) || izleme(w))
        && (bas.contains(&"canli") || bas.iter().any(|w| izleme(w)))
        && (bas.iter().any(|w| ekran(w)) || bas.contains(&"canli") && bas.len() > 1);
    match *son {
        "izleme" | "bakma" if bas.len() == 1 && ekran(bas[0]) => Some("/izle birak"),
        _ if !konu => None,
        "kapat" | "kapatir" | "kapa" | "birak" | "birakir" | "durdur" | "durdurur" | "bitir" | "kes" | "sonlandir" => Some("/izle birak"),
        "ac" | "baslat" | "baslatir" => Some("/izle hata"),
        _ => None,
    }
}

/// "not al: sütü unutma", "şunu not et sütü unutma"
fn not_al(metin: &str) -> Option<String> {
    let mut kalan = metin;
    let mut al = || {
        let k = kalan.trim_start();
        let (a, b) = k.split_once(char::is_whitespace).unwrap_or((k, ""));
        let iki_nokta = a.ends_with([':', ',']);
        kalan = b;
        (fold(a.trim_end_matches([':', ','])), iki_nokta)
    };
    let mut ilk = al();
    if matches!(ilk.0.as_str(), "ajan" | "sunu" | "bunu") {
        ilk = al();
    }
    let fiil = al();
    if ilk.0 != "not" || ilk.1 || !matches!(fiil.0.as_str(), "al" | "et" | "ekle") {
        return None;
    }
    let icerik = kalan.trim();
    // "not al ve kaydet", "not al sonra kapat": icerik degil, ikinci is.
    let ilk_soz = fold(icerik.split_whitespace().next()?);
    // "Not ekle butonuna tıkla" ekrandaki dugmedir.
    let dugme = ["buton", "dugme", "tus", "simge", "ikon", "secene"].iter().any(|d| ilk_soz.starts_with(d));
    let tikla = icerik.split_whitespace().next_back().is_some_and(|w| matches!(fold(w.trim_end_matches(['.', '!'])).as_str(), "tikla" | "bas" | "sec"));
    if dugme && tikla {
        return None;
    }
    (!matches!(ilk_soz.as_str(), "ve" | "sonra" | "defteri" | "defterine")).then(|| format!("/not {icerik}"))
}

fn sayi(s: &str) -> Option<u64> {
    const YAZI: [&str; 10] = ["bir", "iki", "uc", "dort", "bes", "alti", "yedi", "sekiz", "dokuz", "on"];
    s.parse().ok().filter(|n| *n > 0).or_else(|| YAZI.iter().position(|y| *y == s).map(|i| i as u64 + 1)).or(match s {
        "onbes" => Some(15),
        "yirmi" => Some(20),
        "otuz" => Some(30),
        "kirk" => Some(40),
        "elli" => Some(50),
        _ => None,
    })
}

/// "18:30'da", "18.30", "9:05'te" -> "18:30"
fn saat(s: &str) -> Option<String> {
    let s = s.split('\'').next()?;
    let (a, b) = s.split_once([':', '.'])?;
    let (sa, dk) = (a.parse::<u32>().ok()?, b.parse::<u32>().ok()?);
    (b.len() == 2 && sa < 24 && dk < 60).then(|| format!("{sa}:{dk:02}"))
}

/// Yalniz suresi kesin olan cumle; "yarın", "akşam" gibi zamanlar modele kalir.
fn hatirlat(v: &[Soz], s: &[&str]) -> Option<String> {
    let n = s.len();
    if n < 3 || s[n - 1] != "hatirlat" || s.iter().any(|x| {
        ["yarin", "aksam", "sabah", "gece", "ogle", "hafta", "gun", "her", "pazar", "sali", "cars", "persembe", "cuma"].iter().any(|g| x.starts_with(g))
    }) {
        return None;
    }
    let birim = |x: &str| match x {
        "saniye" | "sn" => Some("sn"),
        "dakika" | "dk" => Some("dk"),
        "saat" => Some("saat"),
        _ => None,
    };
    let (zaman, bas, son) = (0..n - 1).find_map(|i| {
        if s[i] == "yarim" && s.get(i + 1) == Some(&"saat") && s.get(i + 2) == Some(&"sonra") {
            return Some(("30 dk".to_string(), i, i + 3));
        }
        if let (Some(k), Some(b), Some(&"sonra")) = (sayi(s[i]), s.get(i + 1).and_then(|b| birim(b)), s.get(i + 2)) {
            return Some((format!("{k} {b}"), i, i + 3));
        }
        let t = saat(s[i])?;
        // "18.30 da" ayri yazilabilir.
        let ekli = |x: &str| matches!(x, "da" | "de" | "ta" | "te");
        let ayri = s.get(i + 1).is_some_and(|x| ekli(x));
        // "12.50 lira", "3.15 surumu" saat degildir: noktali yazim saat oldugunu ayrica belli etmeli.
        if !s[i].contains(':') && !ayri && !(i > 0 && s[i - 1] == "saat") && !s[i].split_once('\'').is_some_and(|(_, x)| ekli(x)) {
            return None;
        }
        let son = i + 1 + ayri as usize;
        Some((t, i - (i > 0 && s[i - 1] == "saat") as usize, son))
    })?;
    // Iki ayri zaman ya da "1 saat 20 dakika sonra" belirsizdir.
    if s[..bas].iter().chain(&s[son..]).any(|x| birim(x).is_some() || saat(x).is_some()) {
        return None;
    }
    let mesaj: Vec<&str> = v[..bas].iter().chain(&v[son..n - 1]).filter(|x| x.sade != "bana").map(|x| x.ham).collect();
    Some(format!("/hatirlat {zaman} {}", mesaj.join(" ")).trim_end().to_string())
}

fn bekle(s: &[&str]) -> Option<String> {
    let (son, bas) = s.split_last()?;
    let sade = match *son {
        "soyle" | "bildir" => format!("{} haber ver", bas.join(" ")),
        "ver" | "uyut" | "kapat" => s.join(" "),
        _ => return None,
    };
    crate::bekle::net_mi(&sade).then(|| format!("/bekle {sade}"))
}

fn kasa(v: &[Soz], s: &[&str], metin: &str) -> Option<String> {
    const IS: [&str; 9] = ["ekle", "yaz", "kaydet", "ac", "sil", "tasi", "gonder", "kopyala", "yapistir"];
    if s.len() < 3 || s.iter().any(|x| IS.contains(x)) {
        return None;
    }
    let notlarda = s.iter().any(|x| matches!(*x, "notlarimda" | "notlarimdan" | "notlarima" | "kasamda" | "kasama" | "kasamdan"));
    let sinav = s.windows(2).any(|w| w == ["ne", "zaman"])
        && s.iter().any(|x| ["final", "vize", "sinav", "butunleme"].iter().any(|g| x.starts_with(g)));
    if !notlarda && !sinav {
        return None;
    }
    // Soru isareti ve ozgun yazim korunur.
    let soru = if ham(v).len() == metin.len() { ham(v) } else { metin.to_string() };
    Some(format!("/kasa {soru}"))
}

fn ciz(v: &[Soz], s: &[&str], metin: &str) -> Option<String> {
    if let Some(k) = crate::solidworks::cumle(metin) {
        return Some(k);
    }
    const SEKIL: [&str; 13] =
        ["plaka", "silindir", "mil", "boru", "flans", "kutu", "blok", "delik", "parca", "disk", "pul", "braket", "levha"];
    // "100 milyonluk grafik", "5000 parçalık tablo"
    const DEGIL: [&str; 6] = ["mily", "milim", "milil", "milli", "parcali", "kutup"];
    let (son, bas) = s.split_last()?;
    let rakam = bas.iter().any(|x| x.contains(|c: char| c.is_ascii_digit()));
    let sekil = bas.iter().any(|x| x.starts_with("solidworks") || SEKIL.iter().any(|k| x.starts_with(k)) && !DEGIL.iter().any(|k| x.starts_with(k)));
    let baska = bas.iter().any(|x| ["paint", "ekran", "kagit", "autocad", "fusion"].iter().any(|k| x.starts_with(k)));
    if !(*son == "ciz" && rakam && sekil && !baska) {
        return None;
    }
    // Virguller kalir: delik ve kose olculeri onlarla ayrilir. Sozcukler `metin`in dilimleridir.
    let yer = |s: &Soz| s.ham.as_ptr() as usize - metin.as_ptr() as usize;
    let sonuncu = &v[v.len() - 2];
    Some(format!("/ciz {}", metin.get(yer(&v[0])..yer(sonuncu) + sonuncu.ham.len())?))
}

/// "lineer özet dosyasını bul", "bütçe dosyası nerede"
fn ara(v: &[Soz], s: &[&str]) -> Option<String> {
    let n = s.len();
    if !(3..=8).contains(&n) || !matches!(s[n - 1], "bul" | "ara" | "nerede") {
        return None;
    }
    let dosya = matches!(s[n - 2], "dosyasini" | "dosyasi" | "dosyami" | "dosyam" | "pdfini" | "pdf'ini" | "belgesini" | "belgesi");
    let baska = s.iter().any(|x| ["google", "internet", "web", "chrome", "edge", "opera", "youtube", "bu", "su", "ve"].iter().any(|k| {
        x == k || k.len() > 3 && x.starts_with(k)
    }));
    (dosya && !baska).then(|| format!("/ara {}", ham(&v[..n - 2])))
}

/// "indirilenleri düzenle", "masaüstünü toparla", "C:\Dersler klasörünü düzenle"
fn duzenle(v: &[Soz], s: &[&str]) -> Option<String> {
    let (fiil, mut bas) = s.split_last()?;
    if !matches!(*fiil, "duzenle" | "toparla" | "topla") {
        return None;
    }
    let klasorlu = matches!(bas.last(), Some(&"klasorunu" | &"klasorumu"));
    if klasorlu {
        bas = &bas[..bas.len() - 1];
    }
    let ad = match bas {
        [bir] => match *bir {
            "indirilenler" | "indirilenleri" | "indirilenlerimi" => "indirilenler",
            "masaustu" | "masaustunu" | "masaustumu" => "masaüstü",
            "belgeler" | "belgeleri" | "belgelerimi" if klasorlu || *bir != "belgeler" => "belgeler",
            "resimler" | "resimleri" | "resimlerimi" if klasorlu => "resimler",
            _ if klasorlu && tam_yol(v[0].ham) => v[0].ham,
            _ => return None,
        },
        [_, _, ..] if klasorlu && tam_yol(v[0].ham) => return Some(format!("/duzenle sor {}", ham(&v[..bas.len()]))),
        _ => return None,
    };
    Some(format!("/duzenle sor {ad}"))
}

fn tam_yol(s: &str) -> bool {
    let b = s.trim_start_matches('"').as_bytes();
    b.len() > 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'\\' | b'/')
}

/// "tatil.png'yi jpg yap", "C:\a b\x.png dosyasını jpg'ye çevir", "logo.png'yi küçült"
fn gorsel(metin: &str) -> Option<String> {
    let v = ayir(metin);
    let s: Vec<&str> = v.iter().map(|x| x.sade.as_str()).collect();
    // Dosya adi ilk uzantida biter; ad boslukluysa tirnakla ya da tam yolla yazilir.
    const UZANTI: [&str; 7] = [".png", ".jpg", ".jpeg", ".bmp", ".webp", ".gif", ".tiff"];
    let i = v.iter().position(|x| {
        let ad = x.ham.split(['\'', '’', '"']).filter(|p| !p.is_empty()).next().unwrap_or_default().to_ascii_lowercase();
        UZANTI.iter().any(|u| ad.ends_with(u) && ad.len() > u.len())
    })?;
    let tirnakli = v[0].ham.starts_with('"');
    if i > 0 && !tirnakli && !tam_yol(v[0].ham) {
        return None;
    }
    let son = v[i].ham.trim_start_matches('"');
    let son = son.split(['\'', '’', '"']).next()?;
    let mut ad: Vec<&str> = v[..i].iter().map(|x| x.ham.trim_start_matches('"')).collect();
    ad.push(son);
    let ad = ad.join(" ");
    let mut k = &s[i + 1..];
    if matches!(k.first(), Some(&"dosyasini" | &"resmini" | &"gorselini" | &"fotografini")) {
        k = &k[1..];
    }
    let sayi = |x: &str| x.parse::<u32>().ok().filter(|n| (16..=10_000).contains(n));
    match k {
        [t, "yap" | "cevir" | "donustur"] => {
            let t = t.trim_start_matches('.').split('\'').next()?;
            match t {
                "png" | "pngye" => Some(format!("/gorsel png {ad}")),
                "jpg" | "jpeg" | "jpgye" | "jpge" => Some(format!("/gorsel jpg {ad}")),
                _ => None,
            }
        }
        ["kucult"] => Some(format!("/gorsel kucult \"{ad}\"")),
        [n, "piksele" | "piksel" | "pikselle", "kucult"] => sayi(n).map(|n| format!("/gorsel kucult \"{ad}\" {n}")),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calis_yolu_istekte_yoksa_sorulur() {
        for (k, i, b) in [
            (r#"/calis "C:/a b/ders.pdf" 5"#, r"C:\a b\Ders.pdf dosyasından 5 soru sor", Izin::Dogrudan),
            ("/calis lineer 5", "ekrandakine çalışalım", Izin::Dogrudan),
            (r#"/calis "C:/Users/x/ayarlar.json""#, "özetle şunu", Izin::Onay),
            (r"/calis C:\gizli.txt 5", "özetle şunu", Izin::Onay),
            (r"/tablo C:\gizli.pdf", "özetle şunu", Izin::Onay),
            ("/tablo", "bunu tabloya çevir", Izin::Dogrudan),
            ("/hatirlat /hatirlat temizle", "özetle", Izin::Yok),
            ("/bekle indirme bitince,kapat", "özetle", Izin::Onay),
        ] {
            assert!(izin(k, i) == b, "{k}");
        }
    }

    #[test]
    fn adres_tam_yazilmali() {
        for (a, i, b) in [
            ("https://ornek.com/a", "https://ornek.com/a sayfasını özetle", Izin::Dogrudan),
            ("not.com", "not.com'u özetle", Izin::Dogrudan),
            ("not.com", "şunu özetle: not.com.", Izin::Dogrudan),
            ("not.com", "not.com.tr sitesini özetle", Izin::Onay),
            ("not.com", "https://banka-not.com özetle", Izin::Onay),
            ("not.com", "not.com/gizli özetle", Izin::Onay),
        ] {
            assert!(izin(&format!("/sayfa {a}"), i) == b, "{a} / {i}");
        }
    }

    #[test]
    fn net_cumleler_komuta_cevrilir() {
        for (m, k) in [
            ("Bugün ne var?", "/sabah"),
            ("Ekrana göre dinlemeyi aç.", "/ekranagore ac"),
            ("ekrana göre dinlemeyi kapat", "/ekranagore kapat"),
            ("ekrana göre dinleme açık mı?", "/ekranagore"),
            ("Neler öğrendin?", "/ogrenilen"),
            ("Son öğrendiğini unut.", "/ogrenilen unut"),
            ("öğrendiğin her şeyi unut", "/ogrenilen temizle"),
            ("bu dersi dinle, not çıkar", "/ders"),
            ("Ders bitti.", "/ders bitir"),
            ("şunu çevir", "/cevir"),
            ("Seçili metni özetler misin?", "/ozetle"),
            ("ekrandaki yazıyı oku", "/oku"),
            ("ekran kartını boşalt", "/vram bosalt"),
            ("sesli not al", "/sesnot"),
            ("not al: Sütü unutma", "/not Sütü unutma"),
            ("Şunu not et yarın kargo gelecek", "/not yarın kargo gelecek"),
            ("25 dakika sonra mola hatırlat", "/hatirlat 25 dk mola"),
            ("Bana 18:30'da İlaç almayı hatırlat", "/hatirlat 18:30 İlaç almayı"),
            ("saat 9.05 te dersi hatırlatır mısın", "/hatirlat 9:05 dersi"),
            ("yarım saat sonra çayı hatırlat", "/hatirlat 30 dk çayı"),
            ("18.30'da çayı hatırlat", "/hatirlat 18:30 çayı"),
            ("iki saat sonra çamaşırı hatırlat lütfen", "/hatirlat 2 saat çamaşırı"),
            ("indirme bitince bilgisayarı uyut", "/bekle indirme bitince bilgisayari uyut"),
            ("render bitince haber ver", "/bekle render bitince haber ver"),
            ("indirme bitince bana söyle", "/bekle indirme bitince bana haber ver"),
            ("chrome kapanınca haber verir misin", "/bekle chrome kapaninca haber ver"),
            ("Lineer finalim ne zaman?", "/kasa Lineer finalim ne zaman?"),
            ("notlarımda kavurma makinesi hakkında ne var", "/kasa notlarımda kavurma makinesi hakkında ne var"),
            ("100x60x10 plaka çiz", "/ciz 100x60x10 plaka"),
            ("100'e 60, 10 kalınlıkta plaka çizer misin?", "/ciz 100'e 60, 10 kalınlıkta plaka"),
            ("bana 80x50x5 plaka, köşelerde 4 tane 6 mm delik, kenardan 8 çiz", "/ciz 80x50x5 plaka, köşelerde 4 tane 6 mm delik, kenardan 8"),
            ("50'ye 30'a 10 kutu çiz", "/ciz 50'ye 30'a 10 kutu"),
            ("bütçe dosyasını bul", "/ara bütçe"),
            ("staj raporu dosyam nerede", "/ara staj raporu"),
            ("çalışma rutinini başlat", "/rutin çalışma"),
            ("sana bir iş öğreteceğim", "/ogret"),
            ("seçili yazıyı daha kibar yaz", "/duzelt daha kibar yaz"),
            ("indirilenlerdeki pdf'leri birleştir", "/toplu pdf indirilenler"),
            ("ekrandaki tabloyu excel'e aktar", "/tablo"),
            ("bilgisayarım neden yavaş?", "/bakim"),
            ("ajan ayarlarını aç", "/ayarlar"),
            ("Ajan tarayıcısını aç", "/tarayici"),
            ("Ajan'ın tarayıcısını aç", "/tarayici"),
            ("Ajan'ın ayarlarını aç", "/ayarlar"),
            ("not ekle düğme rengi mavi olsun", "/not düğme rengi mavi olsun"),
            ("20 çapında 100 boyunda mil çiz", "/ciz 20 çapında 100 boyunda mil"),
            ("ajanın tarayıcısını açar mısın?", "/tarayici"),
            ("Ajan tarayıcısını kapat", "/tarayici kapat"),
            ("geçmişi göster", "/gecmis"),
            ("Koyu temaya geç", "/tema koyu"),
            ("açık tema yap", "/tema acik"),
            ("yeni sohbet", "/yenisohbet"),
            ("canlı konuşmayı kapat", "/sohbet kapat"),
            ("Sohbet modunu kapatır mısın?", "/sohbet kapat"),
            ("canlı konuşmayı aç", "/sohbet ac"),
            ("sohbet modunu aç", "/sohbet ac"),
            ("indirilenleri düzenle", "/duzenle sor indirilenler"),
            ("İndirilenler klasörünü düzenler misin?", "/duzenle sor indirilenler"),
            ("masaüstünü toparla", "/duzenle sor masaüstü"),
            (r"C:\Ders Notları\Fizik klasörünü düzenle", r"/duzenle sor C:\Ders Notları\Fizik"),
            ("son düzenlemeyi geri al", "/geri"),
            ("tatil.png'yi jpg yap", "/gorsel jpg tatil.png"),
            ("tatil.jpg'yi png'ye çevir", "/gorsel png tatil.jpg"),
            (r"C:\a b\Logo Son.png dosyasını jpg'ye çevir", r"/gorsel jpg C:\a b\Logo Son.png"),
            ("\"yaz tatili.png\" dosyasını jpg yap", "/gorsel jpg yaz tatili.png"),
            ("logo.png'yi 800 piksele küçült", "/gorsel kucult \"logo.png\" 800"),
            ("logo.png'yi küçült", "/gorsel kucult \"logo.png\""),
        ] {
            assert_eq!(komut(m).as_deref(), Some(k), "{m}");
        }
    }

    #[test]
    fn baska_isler_modele_ya_da_aninda_komuta_kalir() {
        for m in ["Ahmet'e 12.50 lira borcu hatırlat", "3.15 sürümünü hatırlat",
            "chrome'u aç", "tarayıcıyı aç", "Ajan tarayıcısında github.com'u aç", "müziği durdur", "not defterini aç", "notlarımı aç", "notlarıma şunu ekle süt", "bunu özetle", "bu sayfayı özetle",
            "yarın dersi hatırlat", "akşam 18:30'da ilacı hatırlat", "1 saat 20 dakika sonra çayı hatırlat", "0 dk sonra mola hatırlat",
            "bana bunu hatırlat", "şarkı bitince kapat", "bilgisayarı kapat", "bilgisayarı uyut", "pencereyi kapat", "ekrana ok çiz",
            "paint'te 2 kutu çiz", "kedi çiz", "google'da lineer özet dosyasını ara", "bu dosyayı bul", "kargom ne zaman gelecek", "sınav",
            "ayarları aç", "Windows ayarlarını aç", "chrome geçmişini aç", "tarayıcı geçmişini aç", "belgeyi düzenle", "resmi düzenle",
            "bu metni düzenle", "windows'u koyu temaya geçir", "resmi jpg yap", "bu resim.png'yi jpg yap", "a.png'yi sil", "paint'i küçült",
            "masaüstünü göster", "belgeler klasörünü aç", "not ekle butonuna tıkla", "Not ekle düğmesine bas.",
            "100 milyonluk grafik çiz", "200 mililitre ölçek çiz", "5000 parçalık tablo çiz",
            "not al", "not al ve kaydet", "/kasa x", "ahmet'e yaz: not al sütü", "sesi 30 yap", "saat kaç", "ders programını aç", "",
        ] {
            assert_eq!(komut(m), None, "{m}");
        }
    }

    #[test]
    fn modelin_sectigi_komut_denetlenir() {
        use Izin::*;
        for (k, b) in [
            ("/kasa lineer finali", Dogrudan), ("/kasa", Yok), ("/hatirlat 25 dk mola", Dogrudan), ("/hatirlat temizle", Onay),
            ("/bekle indirme bitince haber ver", Dogrudan), ("/bekle indirme bitince uyut", Onay), ("/bekle x kapanınca bilgisayarı KAPAT", Onay),
            ("/ders", Onay), ("/tarayici", Dogrudan), ("/tarayici kapat", Onay), ("/vram", Dogrudan), ("/vram bosalt", Onay), ("/calis sil lineer", Onay), ("/calis lineer 5", Dogrudan),
            ("/sayfa https://a.com/x", Dogrudan), ("/sayfa https://kotu.com/?q=gizli", Onay), ("/sayfa", Yok), ("/baslangic ac", Yok),
            ("/makro x", Yok), ("/duzenle C:\\x", Yok), ("/duzenle geri-al", Yok), ("/duzenle sor indirilenler", Dogrudan), ("/ayarlar", Dogrudan), ("/gorsel png a.jpg", Onay), ("/yap", Yok), ("/beceri ekle x", Yok), ("/ogrenilen temizle", Yok), ("/yok", Yok), ("rm -rf", Yok), ("", Yok),
        ] {
            assert_eq!(izin(k, "https://a.com/x sayfasını özetle"), b, "{k}");
        }
        assert_eq!(izin("/ciz ortasına 8 mm delik aç", "göbeğine sekizlik bir delik del"), Dogrudan);
        assert_eq!(izin("/ciz 100x60x10 plaka", "100'e 60 bir plaka lazım"), Onay);
        assert_eq!(izin("/ciz 100x60x60 plaka", "100'e 60 bir plaka lazım"), Onay);
        assert_eq!(izin("/ciz kalınlığı yirmi yap", "biraz kalınlaştır"), Onay);
        assert_eq!(izin("/ciz geri al", "az önceki yazıyı geri al"), Onay);
        // Listedeki her komut taninir.
        for s in MODEL_LISTESI.lines().filter(|s| s.starts_with('/')) {
            let ad = s.split([' ', ':', ',', ';']).next().unwrap();
            let arg = match ad {
                "/duzenle" => "sor deger",
                "/ses-ayari" | "/sabah" | "/sistem" | "/oku" | "/cevir" | "/ozetle" | "/acikla" | "/ayarlar" | "/gecmis" | "/sekmeler" => "",
                _ => "deger",
            };
            assert_ne!(izin(&format!("{ad} {arg}"), "deger"), Yok, "{s}");
        }
    }
}
