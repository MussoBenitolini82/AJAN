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
fn orta_isler_guclu_modele() {
    for m in [
        "son gelen faturayı Excel'e ekle", "hocaya kibar bir mail yaz", "chrome'u açıp hava durumuna gir",
        "indirilenleri sil", "bunu özetle", "bu hatanın nedeni ne", "dosyayı kaydet", "tüm sekmeleri kapat", "belgedeki metni büyük harfe çevirip aynı yere yaz", "gönder tuşuna bas", "sepeti onayla butonuna tıkla", "sil düğmesine tıkla", "ahmete bi yazsana", "en ucuz bileti aç",
        "youtube'u aç sonra lofi ara", "bunu satın al", "kendine iyi davran olur mu dostum",
    ] {
        assert_eq!(s(m), "zor", "{m}");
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
    assert!(Gidis { hata: 2, ..g }.devret().is_some());
    assert!(Gidis { adim: 10, ..g }.devret().is_some());
    assert_eq!(Gidis { adim: 9, hata: 1 }.devret(), None);
}
