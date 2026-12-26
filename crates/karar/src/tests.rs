use super::*;

fn s(m: &str) -> &'static str {
    match karar_ver(m) {
        Karar::Sor(_) => "sor",
        Karar::Model { seviye: Seviye::Kolay, .. } => "kolay",
        Karar::Model { .. } => "zor",
    }
}
fn e(m: &str) -> Option<Ekran> {
    match karar_ver(m) {
        Karar::Model { ekran, .. } => Some(ekran),
        Karar::Sor(_) => None,
    }
}

#[test]
fn agir_ve_riskli_isler_guclu_modele() {
    for m in [
        "son gelen faturayı Excel'e ekle", "hocaya kibar bir mail yaz", "Hoca'ya kibar bir mail yaz",
        "indirilenleri sil", "bunu özetle", "bu hatanın nedeni ne", "belgedeki metni büyük harfe çevirip aynı yere yaz",
        "sepeti onayla butonuna tıkla", "sil düğmesine tıkla", "ahmete bi yazsana", "en ucuz bileti aç",
        "bunu satın al", "kendine iyi davran olur mu dostum",
        "bu iki PDF'i karşılaştırıp rapor hazırla", "eski dosyaları sil", "eski dosyaları çöpe at", "masaüstündeki dosyaları at",
        "WhatsApp'ı sil", "python kur", "Ahmet'e 500 lira para gönder", "faturayı öde", "hatayı bul",
        "Excel'e şu listeyi özetleyip yaz", "not defterine alışveriş listesi yaz", "her dosyayı açıp kaydet",
        "mesajlara bakıp varsa cevap yaz", "bana uygun olanı seç", "raporu özetleyip Ahmet'e gönder", "şu dosyayı siler misin",
        "eski dosyaları silip Ahmet'e bitti diye yaz", "dosyaları silip bitti diye yaz",
        "ayarlara girip bilgisayarı sıfırla", "diski seçip formatla", "çöp kutusunu açıp boşalt", "kaldır düğmesine tıkla",
        "chrome'u aç, youtube'a gir, lofi ara, ilkini oynat, sesi aç, sonra pencereyi kapat",
    ] {
        assert_eq!(s(m), "zor", "{m}");
    }
}

#[test]
fn gunluk_zincirler_ve_dikte_hizli_modele() {
    let uzun = "Antigravity'ye şunu yaz: projedeki bütün testleri çalıştır, hata varsa nedenini araştır ve düzelt, sonra eski \
                dosyaları sil, her adımı özetle ve bana kısa bir rapor hazırla; bittiğinde neler değiştiğini tek tek anlat";
    for m in [
        "WhatsApp'ı açıp Ahmet'e yaz ki yarın geliyorum", uzun, "chrome'u açıp hava durumuna gir", "youtube'u aç sonra lofi ara",
        "tüm sekmeleri kapat", "dosyayı kaydet", "gönder tuşuna bas", "WhatsApp'tan Ahmet'e selam gönder",
        "WhatsApp'ta Ahmet'e yarın akşam sekizde her zamanki yerde buluşalım, sen de iki kahve al ve oku yaz",
        "Ahmet'e WhatsApp'tan eve varınca haber ver diye yaz", "WhatsApp'ta Ahmet'i bulup selam yaz", "Ahmet'e selam at",
        "Ahmet'e yarın geliyorum diye mesaj at", "YouTube'da lofi bul", "WhatsApp'ta Ahmet'e \"ne zaman geliyorsun?\" yaz",
        "şu yazıyı kopyalayıp not defterine yapıştır", "yeni sekme açıp github'a gir", "whatsapp'ta ahmete selam yazar mısın",
    ] {
        assert_eq!(s(m), "kolay", "{m}");
    }
}

#[test]
fn tek_acik_adim_hizli_modele() {
    for m in [
        "ayarlar sekmesine tıkla", "AYARLAR SEKMESİNE TIKLA", "arama kutusuna kedi videoları yaz", "ikinci videoyu oynat",
        "soldaki menüyü açar mısın", "yenile tuşuna bas", "en alttaki bağlantıya tıkla", "videoyu duraklat", "alt satıra tıkla", "arama kutusuna \"sil, sonra hepsini gönder\" yaz", "Chrome'un geçmiş sekmesini aç",
    ] {
        assert_eq!(s(m), "kolay", "{m}");
    }
}

#[test]
fn belirsizse_sorar() {
    for m in ["şunu hallet", "bunu sil", "aç", "yapsana", "", "...", "şey", "mavi", "geçen günkü dosyayı aç", "dünkü sayfayı aç", "şunu birine gönder", "bunu bir yere kaydet"] {
        assert_eq!(s(m), "sor", "{m}");
    }
}

#[test]
fn ekran_ihtiyaci() {
    assert_eq!(e("fransa'nın başkenti neresi"), Some(Ekran::Yok));
    assert_eq!(e("ekrandaki hata ne demek"), Some(Ekran::Goruntu));
    assert_eq!(e("kırmızı simgeye tıkla"), Some(Ekran::Goruntu));
}

#[test]
fn bozuk_girdi_panik_etmez() {
    for m in ["\"", "“açık kalan", "'''", "«»", "\u{202e}aç\0", "I\u{307}ÇİN aç", &"aç ".repeat(5000)] {
        karar_ver(m);
    }
}

#[test]
fn takilan_is_devredilir() {
    let g = Gidis::default();
    assert_eq!(g.devret(), None);
    assert!(Gidis { hata: 3, ..g }.devret().is_some());
    assert!(Gidis { adim: 16, ..g }.devret().is_some());
    assert_eq!(Gidis { adim: 15, hata: 2 }.devret(), None);
}

#[test]
fn kisa_taninmayan_is_once_hizli_modele() {
    for m in ["spotify çalma listesi karışık", "sonraki şarkı lütfen hadi müzik", "hesap makinesi doksan altı"] {
        assert!(matches!(karar_ver(m), Karar::Model { seviye: Seviye::Kolay, neden: "kısa iş", .. }), "{m}: {:?}", karar_ver(m));
    }
    // Geri dönüşü zor, uzun ya da görüntü isteyen iş güçlü modelde kalır.
    for m in [
        "masaüstünü komple temizle hemen",
        "bütün diski formatla şimdi",
        "aboneliği iptal et hemen",
        "ekrandaki kırmızı simge yanındaki",
        "proje klasöründeki dosyalarla ilgili geçen haftaki toplantı notları",
    ] {
        assert!(matches!(karar_ver(m), Karar::Model { seviye: Seviye::Zor, .. }), "{m}: {:?}", karar_ver(m));
    }
}

fn sabit(m: &str) -> Option<&'static str> {
    match karar_ver(m) {
        Karar::Sor(c) if !c.ends_with('?') => Some(c),
        _ => None,
    }
}

#[test]
fn anlamsiz_soz_ve_selam_modele_gitmez() {
    for m in ["Ne?", "ne", "NE", "Ne ne?", "Efendim?", "Hı?", "Ha?", "Hmm...", "hmmmm", "Eee?", "Ajan", "hey ajan", "alo?", "Altyazı M.K.", "İzlediğiniz için teşekkürler.", "aaaaaa"] {
        assert_eq!(sabit(m), Some("Buradayım. Ne yapacağımı söyle, yapayım."), "{m}");
    }
    for m in ["Merhaba", "selam ajan", "Günaydın!", "Teşekkür ederim.", "sağ ol", "Teşekkürler Ajan", "iyi geceler"] {
        assert!(sabit(m).is_some(), "{m}");
    }
    // Anlamli kisa soru ve selam iceren is modele gider.
    for m in ["Neden?", "Ne zaman?", "Nasıl?", "ne yapıyorsun", "bu ne", "ne dedin", "anlamadım", "sen kimsin", "neler yapabilirsin", "Ahmet'e merhaba yaz", "merhaba ne demek", "teşekkür maili yaz"] {
        assert!(matches!(karar_ver(m), Karar::Model { .. }), "{m}");
    }
}

#[test]
fn olumsuz_istek_yapilmaz() {
    for m in [
        "chrome'u kapatma", "Chrome’u açma!", "sakın kapatma", "müziği sakın durdurma lütfen", "bu mesajı gönderme", "WhatsApp'tan Ahmet'e selam yazma",
        "hiçbir şeye dokunma", "dosyayı silmeyin", "youtube'u açmak istemiyorum", "yapma", "enter'a basma",
    ] {
        assert_eq!(sabit(m), Some("Tamam, yapmıyorum."), "{m}");
    }
    // Ikinci bir is, ad olan "-ma" ya da baska zamanin isi: hazir cevap yanlis olurdu.
    for m in [
        "chrome'u kapat ama spotify'ı kapatma", "chrome'u açma opera'yı aç", "google'da arama", "dondurma", "Ahmet'e \"kapatma\" yaz", "her gün 9'da haberleri açma",
        "indirme bitince bilgisayarı kapatma", "10 dakika sonra sesi kapatma", "arama kutusuna tıkla", "kapatma tuşuna bas", "kaydırma çubuğunu göster",
    ] {
        assert_ne!(sabit(m), Some("Tamam, yapmıyorum."), "{m}");
    }
}

#[test]
fn taninan_fiil_soru_dogurmaz() {
    for m in [
        "tetrisi oyna", "tetris oynayalım", "satranç oynar mısın", "bilgisayarı uyut", "parlaklığı artır", "sayfayı yazdır", "chrome'dan çık", "chrome'u kapatabilir misin",
        "chrome'u kapatabilirmisin", "whatsapp açılsın", "tamam'a bas", "videoyu beğen",
    ] {
        assert_eq!(s(m), "kolay", "{m}");
    }
    for m in ["önbelleği temizle", "Chrome açık mı", "sesi açtın mı", "ahmete 500 lira gönder", "kart numaramı gir", "100 dolar gönder", "hata varsa söyle"] {
        assert_eq!(s(m), "zor", "{m}");
    }
    for m in ["oyna", "devam et", "devam", "chrome", "tamam aç"] {
        assert_eq!(s(m), "sor", "{m}");
    }
}

#[test]
fn bos_soz_yalniz_anlamsiz_sestir() {
    for m in ["Ne?", "Hı?", "efendim", "Altyazı M.K."] {
        assert!(bos_soz(m), "{m}");
    }
    for m in ["", "evet", "ikincisi", "Neden?", "Merhaba", "kapatma", "Ahmet'e", "o"] {
        assert!(!bos_soz(m), "{m}");
    }
}
