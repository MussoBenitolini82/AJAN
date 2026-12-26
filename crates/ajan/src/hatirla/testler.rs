use super::*;
use crate::hazir::ortam::{element, guvenli_kit, window, Kit};
use serde_json::{json, Value};

#[test]
fn uygun_istekler() {
    for m in ["Haberler sayfasını aç", "yeni sekmede hava durumu ara", "SolidWorks'te ön düzlemi seç", "oynatma listemdeki derslere gir"] {
        assert!(uygun_istek(m), "{m}");
    }
    for m in [
        "bunu aç", "evet", "aç", "en son izlediğim videoyu aç", "yeni bölümü aç", "ekranda ne yazıyor", "Ahmet'e mesaj yaz", "dosyayı sil", "hesabıma giriş yap", "saat kaç",
        "sepete ekle", "bugünkü dersi aç", "videoyu kapat", "/bakim yap", "parola: abc aç", "sonraki sayfaya geç", "4. videoyu aç", "beşinci videoyu aç", "dördüncü sonucu aç", "sonuncu videoyu aç", "aşağıdaki videoyu aç", "soldaki videoyu aç", "devamını aç", "aynısını aç",
        "buradan devamını göster", "akşamki maçı aç",
    ] {
        assert!(!uygun_istek(m), "{m}");
    }
}

/// Iki adimlik is: "Dersler" menusu acilinca "Matematik" belirir, ona basinca baslik degisir.
fn sayfa(k: &Kit) {
    k.fake.with(|w| {
        w.windows = vec![window(1, "chrome.exe", "Okul - Chrome")];
        w.windows[0].foreground = true;
        w.elements = vec![element(1, "link", "Dersler", 10, &[ElementAct::Invoke]), element(2, "link", "Duyurular", 50, &[ElementAct::Invoke])];
        w.focused = None;
        w.on_send = Some(Box::new(|w| match w.sent.len() {
            1 => w.elements.push(element(3, "link", "Matematik", 90, &[ElementAct::Invoke])),
            2 => w.win(1).title = "Matematik dersi - Chrome".into(),
            _ => {}
        }));
    });
}
fn arac(k: &Kit, ad: &str, mut a: Value) -> String {
    a["ekran_id"] = json!(k.look().id);
    let r = motor::mcp::call_direct(&k.engine, ad, a.as_object().unwrap().clone(), &Default::default());
    assert_ne!(r["isError"], true, "{r}");
    r["content"][0]["text"].as_str().unwrap().into()
}
fn ogren(istek: &str) -> Option<Is> {
    let k = guvenli_kit();
    sayfa(&k);
    k.engine.yeni_gorev(Default::default());
    k.engine.bitis_ac();
    arac(&k, "tikla", json!({"no": 1}));
    arac(&k, "tikla", json!({"no": 3, "bitince": "Matematik dersini açtım."}));
    cevir(istek, &k.engine.gorev_izi().expect("iz yok"))
}
const ISTEK: &str = "Matematik dersine gir";

#[test]
fn yapilan_is_ayni_ekranda_yinelenir() {
    let is = ogren(ISTEK).unwrap();
    let yazi = serde_json::to_string(&is).unwrap();
    assert!(!yazi.contains("Dersler") && !yazi.contains("Okul"), "ekran yazisi saklanmaz: {yazi}");
    assert_eq!(serde_json::from_str::<Is>(&yazi).unwrap(), is);
    let k = guvenli_kit();
    sayfa(&k);
    // Oge numaralari baska.
    k.fake.with(|w| w.elements.reverse());
    k.fake.with(|w| w.elements.iter_mut().enumerate().for_each(|(i, x)| x.no = i as u32 + 1));
    let mut d = None;
    let bas = Instant::now();
    let r = yap(&k.engine, &k.stop, &[is], &Default::default(), &mut d).unwrap();
    println!("yineleme {} ms", bas.elapsed().as_millis());
    assert_eq!((r, d.is_some(), k.fake.sent().len()), (Son::Bitti("Matematik dersini açtım.".into()), true, 2));
}

#[test]
fn tutmayan_ekranda_modele_doner() {
    let is = ogren(ISTEK).unwrap();
    let dene = |f: &dyn Fn(&mut crate::hazir::ortam::World)| {
        let k = guvenli_kit();
        sayfa(&k);
        k.fake.with(|w| f(w));
        let mut d = None;
        let r = yap(&k.engine, &k.stop, std::slice::from_ref(&is), &Default::default(), &mut d).unwrap();
        (r, d.is_some(), k.fake.sent().len())
    };
    assert_eq!(dene(&|w| w.win(1).exe = "notepad.exe".into()), (Son::Modele, false, 0), "baska program");
    assert_eq!(dene(&|w| w.elements[0].name = "Notlar".into()), (Son::Modele, false, 0), "hedef yok");
    assert_eq!(dene(&|w| w.elements.push(element(9, "link", "Dersler", 200, &[]))), (Son::Modele, false, 0), "iki hedef");
    // Ikinci hedef hic belirmedi: ilk adim gitti, sonrasi modelin.
    assert_eq!(dene(&|w| w.on_send = None), (Son::Modele, true, 1));
}

#[test]
fn yinelenemeyen_is_saklanmaz() {
    assert!(ogren("Ahmet'e mesaj gönder").is_none());
    let dene = |f: &dyn Fn(&Kit)| {
        let k = guvenli_kit();
        sayfa(&k);
        k.engine.yeni_gorev(Default::default());
    k.engine.bitis_ac();
        f(&k);
        k.engine.gorev_izi().and_then(|iz| cevir(ISTEK, &iz)).is_some()
    };
    assert!(dene(&|k| drop(arac(k, "tikla", json!({"no": 1, "bitince": "Duyurular açıldı."})))));
    assert!(!dene(&|k| drop(arac(k, "tikla", json!({"no": 1})))), "cevap sonuca bagli olabilir");
    assert!(!dene(&|k| drop(arac(k, "tus", json!({"tuslar": "k", "bitince": "Durdurdum."})))), "ac-kapa tusu");
    assert!(!dene(&|k| drop(arac(k, "yaz", json!({"metin": "selam", "bitince": "Yazdım."})))), "arama kutusu degil");
    assert!(!dene(&|k| {
        k.fake.with(|w| w.elements[0].name = "Gönder".into());
        arac(k, "tikla", json!({"no": 1, "bitince": "Bastım."}));
    }));
}

#[test]
fn dosyada_guncellenir_ve_sinirlanir() {
    let d = std::env::temp_dir().join(format!("ajan-hatirla-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let y = d.join("h.json");
    let is = ogren(ISTEK).unwrap();
    for i in 0..EN_COK + 5 {
        sakla(&y, Is { istek: format!("is {i}"), ..is.clone() }).unwrap();
    }
    sakla(&y, is.clone()).unwrap();
    sakla(&y, Is { cumle: "Yeni.".into(), ..is.clone() }).unwrap();
    let v = oku(&y);
    assert_eq!((v.len(), v.iter().filter(|x| x.istek == is.istek).count(), v.last().unwrap().cumle.as_str()), (EN_COK, 1, "Yeni."));
    std::fs::remove_dir_all(&d).unwrap();
}

/// Odaktaki arama kutusuna yazilan is.
fn aramali(k: &Kit, kutu: &str) {
    sayfa(k);
    let kutu = kutu.to_string();
    k.fake.with(move |w| {
        w.elements[1] = element(2, "field", &kutu, 50, &[ElementAct::SetValue]);
        w.elements[1].focused = true;
        w.focused = Some(w.elements[1].clone());
        w.on_send = Some(Box::new(|w| if w.sent.len() == 2 { w.win(1).title = "kedi - Chrome".into() }));
    });
}

#[test]
fn yazi_yalniz_kaydedilen_kutuya_gider() {
    let k = guvenli_kit();
    aramali(&k, "Ara");
    k.engine.yeni_gorev(Default::default());
    k.engine.bitis_ac();
    arac(&k, "adimlar", json!({"adimlar": [{"tur": "yaz", "metin": "kedi"}, {"tur": "tus", "tuslar": "enter"}], "bitince": "Kedi aradım."}));
    let is = cevir("youtube'da kedi ara", &k.engine.gorev_izi().expect("iz yok")).unwrap();
    assert!(is.partiler[0].odak.is_some());
    for (kutu, giden) in [("Bir mesaj yazın", 0), ("Ara", 2)] {
        let k = guvenli_kit();
        aramali(&k, kutu);
        let mut d = None;
        yap(&k.engine, &k.stop, std::slice::from_ref(&is), &Default::default(), &mut d).unwrap();
        assert_eq!((d.is_some(), k.fake.sent().len()), (giden > 0, giden), "{kutu}: {:?}", k.fake.sent());
    }
}

#[test]
fn acilmayan_sayfa_basari_sayilmaz() {
    let k = guvenli_kit();
    sayfa(&k);
    k.fake.with(|w| w.on_send = Some(Box::new(|w| w.elements = vec![element(1, "text", "Bu ders kullanılamıyor", 10, &[])])));
    k.engine.yeni_gorev(Default::default());
    k.engine.bitis_ac();
    arac(&k, "tikla", json!({"no": 1, "bitince": "Dersi açtım."}));
    assert!(k.engine.gorev_izi().is_none());
}

#[test]
fn red_ve_durdurma_modele_donmez() {
    let is = ogren(ISTEK).unwrap();
    let k = guvenli_kit();
    sayfa(&k);
    k.stop.stop();
    let mut d = None;
    assert!(yap(&k.engine, &k.stop, &[is], &Default::default(), &mut d).is_err());
    assert!(d.is_none() && k.fake.sent().is_empty());
}

/// Isaretle ayrilan ya da zamanla degisen istekler ayni soz sayilip yanlis isi yinelemez.
#[test]
fn karisan_istekler_hatirlanmaz() {
    for m in ["C++ dersini aç", "C# dersini aç", "❤️ çalma listesini aç", "başka bir videoya gir", "farklı bir şarkıyı çal", "öbür sekmeye gir", "önümüzdeki dersi göster", "günün videosunu aç", "izlemediğim bölüme gir", "haftanın filmini aç"] {
        assert!(!uygun_istek(m), "{m}");
    }
    for m in ["C dersini aç", "Haberler sayfasını aç!", "YouTube'da, müzik listesini aç…", "Gündem sayfasını aç", "Ayın evreleri sayfasını aç", "başkanlık sayfasını aç", "TCP/IP dersini aç"] {
        assert!(uygun_istek(m), "{m}");
    }
    assert_eq!(anahtar("  HABERLER   sayfasını aç. "), anahtar("haberler sayfasını aç"));
    assert_ne!(anahtar("haberler sayfasını aç"), anahtar("haberler sayfasını açma"));
}

fn klasor(ad: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("ajan-hatirla-{ad}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Yarim kalmis ya da baska bicimdeki kayit isi durdurmaz, kopyasi saklanir ve sonraki kayit calisir.
#[test]
fn bozuk_kayit_dosyasi() {
    let is = ogren(ISTEK).unwrap();
    let tam = serde_json::to_string(&vec![is.clone(), is.clone()]).unwrap();
    let d = klasor("bozuk");
    let y = d.join("h.json");
    assert!(oku(&y).is_empty());
    let mut kotu: Vec<Vec<u8>> = (0..tam.len()).step_by(7).filter(|&i| tam.is_char_boundary(i)).map(|i| tam.as_bytes()[..i].to_vec()).collect();
    kotu.extend([b"{}".to_vec(), b"null".to_vec(), b"[1]".to_vec(), vec![0; 64], vec![0xff, 0xfe], tam.replace("Tikla", "Bilinmeyen").into_bytes()]);
    for k in kotu {
        std::fs::write(&y, &k).unwrap();
        assert!(oku(&y).is_empty());
        sakla(&y, is.clone()).unwrap();
        assert_eq!(oku(&y), [is.clone()]);
        assert_eq!(std::fs::read(d.join("h.json.bozuk")).unwrap(), k);
    }
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
#[cfg(windows)]
fn okunamayan_dosyanin_ustune_yazilmaz() {
    let is = ogren(ISTEK).unwrap();
    let d = klasor("kilitli");
    let y = d.join("h.json");
    sakla(&y, is.clone()).unwrap();
    let tut = crate::dosya::testler::okunamaz_yap(&y);
    assert!(oku(&y).is_empty() && sakla(&y, Is { istek: "baska is".into(), ..is.clone() }).is_none());
    drop(tut);
    assert_eq!(oku(&y), [is]);
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn es_zamanli_kayitlar_kaybolmaz() {
    let is = ogren(ISTEK).unwrap();
    let d = klasor("yaris");
    let y = d.join("h.json");
    std::thread::scope(|s| {
        for i in 0..6 {
            let (y, is) = (&y, &is);
            s.spawn(move || (0..10).for_each(|j| sakla(y, Is { istek: format!("is {i} {j}"), ..is.clone() }).unwrap()));
        }
    });
    let v = oku(&y);
    assert_eq!((v.len(), v.iter().map(|x| &x.istek).collect::<std::collections::HashSet<_>>().len()), (60, 60));
    std::fs::remove_dir_all(&d).unwrap();
}

/// Kaniti olmayan (elle bozulmus) kayit basari sayilmaz.
#[test]
fn kanitsiz_kayit_basari_sayilmaz() {
    let is = Is { baslik: None, yeni: vec![], ..ogren(ISTEK).unwrap() };
    let k = guvenli_kit();
    sayfa(&k);
    let mut d = None;
    assert_eq!(yap(&k.engine, &k.stop, &[is], &Default::default(), &mut d).unwrap(), Son::Modele);
    let mut d = None;
    let bos = Is { partiler: vec![], ..ogren(ISTEK).unwrap() };
    assert_eq!((yap(&k.engine, &k.stop, &[bos], &Default::default(), &mut d).unwrap(), d.is_some()), (Son::Modele, false));
}

/// Benzer ama baska ekranlar: hicbir adim gitmez.
#[test]
fn farkli_ekranda_oynamaz() {
    let is = ogren(ISTEK).unwrap();
    let dene = |f: &dyn Fn(&mut crate::hazir::ortam::World)| {
        let k = guvenli_kit();
        sayfa(&k);
        k.fake.with(|w| f(w));
        let mut d = None;
        let r = yap(&k.engine, &k.stop, std::slice::from_ref(&is), &Default::default(), &mut d);
        (r.ok(), d.is_some(), k.fake.sent().len())
    };
    let hic = (Some(Son::Modele), false, 0);
    assert_eq!(dene(&|w| w.elements[0].role = "button".into()), hic, "rolu baska");
    assert_eq!(dene(&|w| w.elements[0].enabled = false), hic, "tiklanamaz");
    assert_eq!(dene(&|w| w.elements[0].name = "Dersler (eski)".into()), hic, "adi baska");
    assert_eq!(dene(&|w| w.elements.clear()), hic, "bos ekran");
    assert_eq!(dene(&|w| w.elements[0].name = "  DERSLER ".into()).1, true, "yazim farki onemsiz");
    // Son adim baska yere cikti: basari denmez.
    let r = dene(&|w| {
        w.on_send = Some(Box::new(|w| match w.sent.len() {
            1 => w.elements.push(element(3, "link", "Matematik", 90, &[ElementAct::Invoke])),
            2 => w.win(1).title = "Fizik dersi - Chrome".into(),
            _ => {}
        }))
    });
    assert_eq!(r, (Some(Son::Modele), true, 2));
    // Hata sayfasi acildi.
    let r = dene(&|w| {
        w.on_send = Some(Box::new(|w| match w.sent.len() {
            1 => w.elements.push(element(3, "link", "Matematik", 90, &[ElementAct::Invoke])),
            2 => {
                w.win(1).title = "Matematik dersi - Chrome".into();
                w.elements.push(element(4, "text", "Sayfa yüklenemedi, tekrar dene", 130, &[]));
            }
            _ => {}
        }))
    });
    assert_eq!(r, (Some(Son::Modele), true, 2));
}

/// Ayni sozun iki programdaki kaydi ayri durur; ondeki programinki oynar.
#[test]
fn ayni_soz_iki_programda() {
    let is = ogren(ISTEK).unwrap();
    let mut baska = Is { cumle: "Baska.".into(), exe: "firefox.exe".into(), ..is.clone() };
    baska.partiler.iter_mut().for_each(|p| p.exe = "firefox.exe".into());
    assert!(!ayni_is(&is, &baska));
    let k = guvenli_kit();
    sayfa(&k);
    let mut d = None;
    let r = yap(&k.engine, &k.stop, &[baska.clone(), is.clone()], &Default::default(), &mut d).unwrap();
    assert_eq!((r, d.as_ref()), (Son::Bitti("Matematik dersini açtım.".into()), Some(&is)));
    // Bozulan kayit silinirken oburu kalir.
    let y = klasor("iki-program").join("h.json");
    sakla(&y, is.clone()).unwrap();
    sakla(&y, baska.clone()).unwrap();
    unut(&y, &is);
    assert_eq!(oku(&y), [baska]);
    std::fs::remove_dir_all(y.parent().unwrap()).unwrap();
}

/// "yanlış yaptın" yalniz hemen onceki ise baglanir.
#[test]
fn araya_giren_sozden_sonra_hayir_silmez() {
    let var = || SON_IS.lock().unwrap().is_some();
    taze(Is { istek: "olmayan deneme isi".into(), ..ogren(ISTEK).unwrap() });
    assert_eq!(soz("Spotify'ı aç"), None);
    assert!(!var());
}

/// Yazi yalniz arama/adres kutusuna gidiyorsa ve hicbir adim belirsiz degilse is saklanir.
#[test]
fn saklanan_adimlar() {
    use motor::IzParti;
    let tus = |k: &str| Action::Key { combo: k.into() };
    let yaz = |t: &str| Action::Type { text: t.into() };
    let tikla = |no| Action::ClickElement { no, button: Button::Left, count: 1 };
    let dene = |exe: &str, odak: u32, actions: Vec<Action>| {
        let mut ogeler = vec![
            element(1, "field", "Ara", 10, &[ElementAct::SetValue]),
            element(2, "field", "Bir mesaj yazın", 50, &[ElementAct::SetValue]),
            element(3, "button", "Sessize al", 90, &[ElementAct::Toggle]),
            element(4, "link", "Video", 130, &[]),
            element(5, "link", "video", 170, &[]),
            element(6, "link", "Kitaplar", 210, &[]),
            element(7, "field", "Arama", 250, &[ElementAct::SetValue]),
        ];
        ogeler[6].password = true;
        ogeler.iter_mut().for_each(|x| x.focused = x.no == odak);
        let iz = GorevIzi {
            partiler: vec![IzParti { window: Some(window(1, exe, "Okul")), elements: ogeler.clone(), actions }],
            bitince: "Açtım.".into(),
            window: Some(window(1, exe, "Kedi")),
            elements: ogeler,
        };
        cevir("kedi videoları sayfasını aç", &iz)
    };
    let c = "chrome.exe";
    for (ad, exe, odak, a) in [
        ("odaktaki arama kutusu", c, 1, vec![yaz("kedi"), tus("Enter")]),
        ("kutuya basip yazma", c, 2, vec![tikla(1), yaz("kedi"), tus("enter")]),
        ("adres cubugu", c, 2, vec![tus("Ctrl + L"), yaz("okul.edu"), tus("enter")]),
        ("tek adli baglanti", c, 0, vec![tikla(6)]),
        ("alana yazma", c, 0, vec![Action::SetText { no: 1, text: "kedi".into() }, tus("enter")]),
        ("yalniz uygulama acma", c, 0, vec![Action::OpenApp { name: "Spotify".into() }]),
    ] {
        assert!(dene(exe, odak, a).is_some(), "{ad}");
    }
    for (ad, exe, odak, a) in [
        ("mesaj kutusu", c, 2, vec![yaz("kedi")]),
        ("acar acmaz yazma", c, 0, vec![Action::OpenApp { name: "Spotify".into() }, tus("ctrl+f"), yaz("lofi"), tus("enter")]),
        ("arama sonrasi mesaj kutusu", c, 1, vec![yaz("kedi"), tikla(2), yaz("selam")]),
        ("yazisiz enter", c, 1, vec![tus("enter")]),
        ("iki enter", c, 1, vec![yaz("kedi"), tus("enter"), tus("enter")]),
        ("esc sonrasi yazi", c, 1, vec![tus("esc"), yaz("kedi")]),
        ("tarayici olmayan programda ctrl+l", "winword.exe", 0, vec![tus("ctrl+l"), yaz("kedi"), tus("enter")]),
        ("ac-kapa dugmesi", c, 0, vec![tikla(3)]),
        ("ayni adli iki baglanti", c, 0, vec![tikla(4)]),
        ("parola alani", c, 7, vec![yaz("kedi")]),
        ("parola alanina basma", c, 0, vec![tikla(7)]),
        ("olmayan oge", c, 0, vec![tikla(99)]),
        ("satir sonlu yazi", c, 1, vec![yaz("kedi\nköpek")]),
        ("parola yazisi", c, 1, vec![yaz("parola 1234")]),
        ("tehlikeli tus", c, 0, vec![tikla(6), tus("alt+f4")]),
        ("sag tik", c, 0, vec![Action::ClickElement { no: 6, button: Button::Right, count: 1 }]),
        ("cok adim", c, 0, vec![tikla(6); EN_COK_ADIM + 1]),
    ] {
        assert!(dene(exe, odak, a).is_none(), "{ad}");
    }
}
