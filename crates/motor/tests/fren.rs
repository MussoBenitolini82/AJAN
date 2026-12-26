//! Tekrar freni: model aracinin yolundan, sahte masaustunde ve gercek risk kapisiyla.
mod ortam;
use motor::mcp::call_direct;
use motor::*;
use ortak::*;
use ortam::*;
use serde_json::{json, Value};
use std::time::Duration;

struct M(Kit);
impl M {
    fn yeni() -> Self {
        let k = guvenli_kit();
        k.engine.yeni_gorev(Tekrar::Hayir);
        M(k)
    }
    /// Hicbir girdi ekrani degistirmez.
    fn donuk() -> Self {
        let m = Self::yeni();
        m.0.fake.with(|w| w.on_send = Some(Box::new(|w| w.hash -= 1)));
        m
    }
    fn whatsapp() -> Self {
        let m = Self::yeni();
        m.0.fake.with(|w| {
            w.windows.truncate(1);
            (w.win(1).exe, w.win(1).title) = ("WhatsApp.exe".into(), "WhatsApp".into());
            w.elements = vec![
                element(1, "field", "Bir mesaj yazın", 700, &[]),
                element(2, "field", "Arama kutusu", 10, &[]),
                element(3, "button", "Ahmet", 50, &[ElementAct::Invoke]),
                element(4, "button", "Mehmet", 90, &[ElementAct::Invoke]),
                element(5, "button", "Gönder", 660, &[ElementAct::Invoke]),
            ];
            w.focused = Some(w.elements[0].clone());
        });
        m
    }
    fn arac(&self, ad: &str, mut a: Value) -> (String, bool) {
        let ekran = !matches!(ad, "ekrani_gor" | "bekle" | "uygulama_ac" | "pencere_sec" | "komut_calistir");
        if ekran {
            let id = self.0.engine.status().latest_id.unwrap_or_else(|| self.0.look().id);
            a["ekran_id"] = json!(id);
        }
        let r = call_direct(&self.0.engine, ad, a.as_object().unwrap().clone(), &Cancel::default());
        (r["content"][0]["text"].as_str().unwrap().to_string(), r["isError"] == true)
    }
    fn tus(&self, t: &str) -> (String, bool) {
        self.arac("tus", json!({"tuslar": t}))
    }
    fn adimlar(&self, a: Value) -> (String, bool) {
        self.arac("adimlar", json!({"adimlar": a}))
    }
    fn mesaj(&self, m: &str) -> (String, bool) {
        self.adimlar(json!([{"tur":"yaz","metin":m},{"tur":"tus","tuslar":"enter"}]))
    }
    fn giden(&self) -> usize {
        self.0.fake.sent().len()
    }
    fn sorulan(&self) -> usize {
        self.0.fake.with(|w| w.asked.len())
    }
    fn son(&self) -> SonAdim {
        self.0.engine.kanit().son
    }
}
fn uyarili(r: &(String, bool)) -> bool {
    r.0.contains("UYARI")
}
fn ret(r: &(String, bool)) -> bool {
    r.1 && r.0.contains("gönderilmedi")
}

#[test]
fn etkisiz_adim_ikincide_uyarir_ucuncude_gonderilmez() {
    let m = M::donuk();
    let r = m.arac("tikla", json!({"no": 1}));
    assert!(!r.1 && !uyarili(&r), "{r:?}");
    assert_eq!(m.son(), SonAdim::Etkisiz);
    assert!(uyarili(&m.arac("tikla", json!({"no": 1}))));
    let r = m.arac("tikla", json!({"no": 1}));
    assert!(ret(&r) && r.0.contains("Kaydet") && r.0.contains("2 kez"), "{r:?}");
    assert_eq!((m.giden(), m.son()), (2, SonAdim::Hata));
    // Baska adim serbest; bekleme ekleyip ayni adimi yutturmak degil.
    assert!(ret(&m.adimlar(json!([{"tur":"bekle","ms":1},{"tur":"tikla","no":1}]))));
    assert!(!m.arac("tikla", json!({"no": 2})).1);
    assert_eq!(m.giden(), 3);
}

#[test]
fn ekrani_degistiren_tekrar_engellenmez() {
    let m = M::yeni();
    for i in 0..12 {
        for r in [m.tus("tab"), m.arac("kaydir", json!({"dy": 3})), m.arac("tikla", json!({"no": 1}))] {
            assert!(!r.1 && !uyarili(&r), "{i} {r:?}");
        }
    }
    assert_eq!((m.giden(), m.son()), (36, SonAdim::Goruldu));
}

#[test]
fn ses_tusu_ve_bekleme_sayilmaz() {
    let m = M::donuk();
    m.0.look();
    for _ in 0..10 {
        assert!(!m.tus("volumeup").1 && !m.arac("bekle", json!({"ms": 1})).1 && !m.arac("ekrani_gor", json!({})).1);
    }
    assert_eq!((m.giden(), m.son()), (10, SonAdim::Goruldu));
}

#[test]
fn gidip_gelen_dongu_kesilir() {
    let m = M::yeni();
    // Her girdi iki ekran arasinda gecis yapar.
    m.0.fake.with(|w| w.on_send = Some(Box::new(|w| w.hash = if w.hash == 101 { 200 } else { 100 })));
    let mut r = vec![];
    for i in 0..8 {
        r.push(m.tus(if i % 2 == 0 { "left" } else { "right" }));
        if ret(&r[i]) {
            break;
        }
    }
    let ilk = r.iter().position(ret).expect("kesilmedi");
    assert!((4..=6).contains(&ilk), "{ilk} {r:?}");
    assert!(r[ilk].0.contains("arasında") && r[..ilk].iter().any(uyarili));
    assert_eq!(m.giden(), ilk);
}

#[test]
fn asagi_inip_yukari_cikmak_bosa_adim_degil() {
    let m = M::yeni();
    m.0.fake.with(|w| {
        w.on_send = Some(Box::new(|w| {
            let yukari = w.sent.last().unwrap().contains("0,-3");
            w.hash = if yukari { w.hash - 2 } else { w.hash };
        }))
    });
    for dy in [3, 3, 3, 3, 3, 3, 3, -3, -3, -3, -3, -3, -3, -3] {
        let r = m.arac("kaydir", json!({"dy": dy}));
        assert!(!r.1 && !uyarili(&r), "{r:?}");
    }
}

#[test]
fn alti_ilerlemesiz_adimda_durur_ekran_degisince_acilir() {
    let m = M::donuk();
    for t in ["left", "right", "up", "down", "home", "end"] {
        assert!(!m.tus(t).1);
    }
    let r = m.tus("tab");
    assert!(ret(&r) && r.0.contains("kullanıcıya söyle"), "{r:?}");
    assert_eq!(m.giden(), 6);
    m.0.fake.with(|w| w.elements[0].name = "Yeni".into());
    m.arac("ekrani_gor", json!({}));
    assert!(!m.tus("tab").1);
}

#[test]
fn hareketli_sayfada_liste_olcu_olur_tuval_serbesttir() {
    let m = M::yeni();
    m.0.fake.with(|w| w.animate = true);
    let r: Vec<_> = (0..6).map(|_| m.arac("tikla", json!({"no": 1}))).collect();
    assert!(!uyarili(&r[1]) && uyarili(&r[2]) && !r[3].1 && ret(&r[4]), "{r:?}");
    // Oyun: listesi bos ya da sabit, tus hep ayni.
    let m = M::yeni();
    m.0.fake.with(|w| {
        w.animate = true;
        w.elements.truncate(1);
        w.focused = Some(w.elements[0].clone());
    });
    assert!((0..12).all(|_| !m.tus("right").1));
}

#[test]
fn ayni_hata_sayilir_ozetsiz_ekranda_da() {
    let m = M::yeni();
    m.0.fake.with(|w| {
        w.capture_error = Some(Error::Os("yok".into()));
        w.elements[1].enabled = false;
    });
    let r: Vec<_> = (0..3).map(|_| m.arac("tikla", json!({"no": 2}))).collect();
    assert!(r.iter().all(|x| x.1) && !uyarili(&r[0]) && uyarili(&r[1]) && ret(&r[2]), "{r:?}");
    assert!(r[2].0.contains("aynı hatayı"));
    // Goruntu yoksa basarili adim tekrar sayilmaz.
    assert!((0..5).all(|_| !m.arac("tikla", json!({"no": 1})).1));
}

#[test]
fn kullanici_dokununca_ve_yeni_istekte_sifirlanir() {
    let m = M::donuk();
    let bas = || (0..2).for_each(|_| assert!(!m.arac("tikla", json!({"no": 1})).1));
    bas();
    m.0.stop.pause();
    m.0.stop.clear_pause();
    bas();
    assert!(ret(&m.arac("tikla", json!({"no": 1}))));
    m.0.engine.yeni_gorev(Tekrar::Hayir);
    assert_eq!(m.0.engine.kanit(), Kanit::default());
    bas();
    // Istenen tekrar: uyari da ret de yok.
    m.0.engine.yeni_gorev(Tekrar::Evet);
    assert!((0..10).all(|_| {
        let r = m.arac("tikla", json!({"no": 1}));
        !r.1 && !uyarili(&r)
    }));
}

#[test]
fn durdurma_ve_duraklatma_frenden_once_gelir() {
    let m = M::donuk();
    (0..2).for_each(|_| drop(m.arac("tikla", json!({"no": 1}))));
    m.0.stop.pause();
    let r = m.arac("tikla", json!({"no": 1}));
    assert!(r.0.contains("duraklatildi") && !r.0.contains("kez denendi"), "{r:?}");
    m.0.stop.stop();
    let r = m.arac("tikla", json!({"no": 1}));
    assert!(r.0.contains("iki kez Esc"), "{r:?}");
    assert_eq!(m.giden(), 2);
}

#[test]
fn modelsiz_yol_frenlenmez() {
    let m = M::donuk();
    for _ in 0..5 {
        assert!(m.0.go(vec![click(1)]).ok());
    }
    assert_eq!(m.0.engine.kanit(), Kanit::default());
}

#[test]
fn gonderilen_mesaj_ikinci_kez_gitmez() {
    let m = M::whatsapp();
    assert!(!m.mesaj("selam").1);
    assert_eq!((m.giden(), m.sorulan()), (2, 1), "ilk gonderim kapidan gecti");
    // Ekran degismis olsa da: yazi kutuya bile dokulmez.
    let r = m.mesaj("selam");
    assert!(r.1 && r.0.contains("zaten bir kez"), "{r:?}");
    // Ayri cagrilarla da, yeniden yazmadan da.
    assert!(m.tus("enter").1);
    assert!(!m.arac("yaz", json!({"metin": "selam"})).1);
    assert!(m.tus("enter").1);
    assert_eq!((m.giden(), m.sorulan()), (3, 1));
    // Baska metin serbest.
    assert!(!m.mesaj("nasılsın").1);
    // Yeni istek serbest.
    m.0.engine.yeni_gorev(Tekrar::Hayir);
    assert!(!m.mesaj("selam").1);
}

#[test]
fn devirden_sonra_da_gitmez_sayac_payi_acilir() {
    let m = M::whatsapp();
    assert!(!m.mesaj("selam").1);
    m.0.engine.gorev_devri();
    assert!(m.mesaj("selam").1);
    let m = M::donuk();
    for t in ["left", "right", "up", "down", "home", "end"] {
        m.tus(t);
    }
    m.0.engine.gorev_devri();
    assert!(!m.tus("tab").1);
    m.tus("left");
    m.tus("left");
    assert!(ret(&m.tus("left")), "denenmis adim devirden sonra da bilinir");
}

#[test]
fn yarida_kalan_iste_gonderilen_yeniden_gitmez() {
    let m = M::whatsapp();
    assert!(!m.mesaj("selam").1);
    m.0.stop.pause();
    assert!(m.tus("tab").1);
    m.0.stop.clear_pause();
    m.0.engine.gorev_surdur();
    assert_eq!(m.0.engine.kanit(), Kanit::default());
    let r = m.mesaj("selam");
    assert!(r.1 && r.0.contains("zaten bir kez"), "{r:?}");
    assert_eq!(m.sorulan(), 1);
}

/// Bilinen sohbet uygulamasi olmayan sitedeki mesaj alaninda da ses kuskusu soruyu geri getirir.
#[test]
fn kotu_duyulan_mesaj_baska_sitede_de_sorulur() {
    for (kuskulu, siradan) in [(false, true), (true, false)] {
        let m = M::whatsapp();
        m.0.fake.with(|w| (w.win(1).exe, w.win(1).title) = ("chrome.exe".into(), "Instagram".into()));
        m.0.engine.gonderimi_sor(kuskulu);
        assert!(!m.mesaj("selam").1);
        let r = m.0.fake.with(|w| w.asked.clone());
        assert!(r.len() == 1 && r[0].siradan == siradan, "{r:?}");
    }
}

#[test]
fn emin_olunmayan_istekte_gonderim_siradan_sayilmaz() {
    let m = M::whatsapp();
    m.0.engine.gonderimi_sor(true);
    // Arama ve yazma sorulmaz; yalniz gonderim.
    assert!(!m.adimlar(json!([{"tur":"tus","tuslar":"ctrl+f"},{"tur":"yaz","metin":"Ahmet"}])).1);
    assert_eq!(m.sorulan(), 0);
    assert!(!m.mesaj("selam").1);
    let r = m.0.fake.with(|w| w.asked.clone());
    assert!(r.len() == 1 && !r[0].siradan && r[0].detail.contains("doğru duyulduğu kesin değil"), "{r:?}");
    // Dugmeyle gonderim de; izin verilmezse gitmez.
    m.0.fake.with(|w| w.approve = false);
    m.arac("yaz", json!({"metin": "nasılsın"}));
    let n = m.giden();
    assert!(m.arac("tikla", json!({"no": 5})).1);
    assert!(m.giden() == n && !m.0.fake.with(|w| w.asked.last().unwrap().siradan));
    // Yeni istek eski haline doner.
    m.0.fake.with(|w| w.approve = true);
    m.0.engine.yeni_gorev(Tekrar::Hayir);
    assert!(!m.mesaj("tamam").1);
    assert!(m.0.fake.with(|w| w.asked.last().unwrap().siradan));
}

#[test]
fn baska_kisiye_ayni_metin_gider() {
    let m = M::whatsapp();
    let ara = |ad: &str, no: u32| {
        let r = m.adimlar(json!([{"tur":"tus","tuslar":"ctrl+f"},{"tur":"yaz","metin":ad},{"tur":"tikla","no":no}]));
        assert!(!r.1, "{r:?}");
        m.mesaj("selam")
    };
    assert!(!ara("Ahmet", 3).1 && !ara("Mehmet", 4).1);
    let n = m.sorulan();
    assert_eq!(n, 2, "yalniz olagan onaylar");
    assert!(m.0.fake.with(|w| w.asked.iter().all(|a| a.siradan)));
    // Ayni kisi yeniden aranip gonderilirse sorulur ve otomatik izinle gecmez.
    m.0.fake.with(|w| w.approve = false);
    assert!(ara("Mehmet", 4).1);
    let (say, son) = m.0.fake.with(|w| (w.asked.len(), w.asked.last().unwrap().clone()));
    assert!(say == n + 1 && !son.siradan && son.detail.contains("zaten bir kez gönderildi"), "{son:?}");
}

#[test]
fn ayirt_edilemeyen_gonderim_sorulur() {
    let m = M::whatsapp();
    assert!(!m.mesaj("selam").1);
    // Arama yazmadan baska sohbete tiklandi: kime gidecegi kesin degil.
    assert!(!m.arac("tikla", json!({"no": 4})).1);
    assert!(!m.mesaj("selam").1, "kullanici onayladi");
    assert!(m.0.fake.with(|w| w.asked.len() == 2 && !w.asked[1].siradan));
    // Baslik degistiyse baska sohbettir.
    let m = M::whatsapp();
    assert!(!m.mesaj("selam").1);
    m.0.fake.with(|w| w.win(1).title = "Mehmet - WhatsApp".into());
    m.arac("ekrani_gor", json!({}));
    assert!(!m.mesaj("selam").1);
    assert!(m.0.fake.with(|w| w.asked.iter().all(|a| a.siradan)));
}

#[test]
fn enterdan_sonra_dugme_sorulur_dugme_ikinci_kez_reddedilir() {
    let m = M::whatsapp();
    m.mesaj("selam");
    m.0.fake.with(|w| w.approve = false);
    assert!(m.arac("tikla", json!({"no": 5})).1);
    assert_eq!(m.sorulan(), 2);
    let m = M::whatsapp();
    m.arac("yaz", json!({"metin": "selam"}));
    assert!(!m.arac("tikla", json!({"no": 5})).1);
    let r = m.arac("tikla", json!({"no": 5}));
    assert!(r.1 && r.0.contains("zaten bir kez") && m.sorulan() == 1, "{r:?}");
}

#[test]
fn acik_istek_ve_dis_istemci() {
    let m = M::whatsapp();
    m.0.engine.yeni_gorev(Tekrar::Evet);
    assert!(!m.mesaj("selam").1 && !m.mesaj("selam").1);
    assert!(m.0.fake.with(|w| w.asked.iter().all(|a| a.siradan)));
    m.0.engine.yeni_gorev(Tekrar::Belki);
    assert!(!m.mesaj("selam").1 && !m.mesaj("selam").1);
    assert!(m.0.fake.with(|w| w.asked.len() == 4 && !w.asked[3].siradan));
}

#[test]
fn silme_yalniz_ayni_ekranda_durdurulur() {
    let kur = |donuk: bool| {
        let m = if donuk { M::donuk() } else { M::yeni() };
        m.0.fake.with(|w| {
            w.elements.push(element(9, "row", "a.txt", 200, &[ElementAct::Select]));
            w.focused = Some(w.elements[4].clone());
        });
        m
    };
    let m = kur(false);
    assert!((0..3).all(|_| !m.tus("delete").1), "ekran degisiyor: siradaki oge");
    assert_eq!(m.sorulan(), 3, "her silme yine sorulur");
    let m = kur(true);
    assert!(!m.tus("delete").1);
    let r = m.tus("delete");
    assert!(r.1 && r.0.contains("zaten bir kez") && m.sorulan() == 1, "{r:?}");
}

#[test]
fn reddedilen_onay_ve_engel_frenle_acilmaz() {
    let m = M::whatsapp();
    m.0.fake.with(|w| w.approve = false);
    let r: Vec<_> = (0..3).map(|_| m.tus("enter")).collect();
    assert!(r.iter().all(|x| x.1) && ret(&r[2]), "{r:?}");
    assert_eq!((m.giden(), m.sorulan()), (0, 1), "hayır denen soru yinelenmez");
}

#[test]
fn kanit_son_adimdan_gelir() {
    let m = M::yeni();
    assert!(!m.arac("tikla", json!({"no": 1})).1);
    assert_eq!(m.0.engine.kanit(), Kanit { arac: 1, son: SonAdim::Goruldu });
    // Belirsiz basis: sonradan bakinca kanit olur.
    m.0.fake.with(|w| w.act_error = Some(Error::Timeout));
    assert!(m.arac("tikla", json!({"no": 1})).1);
    assert_eq!(m.son(), SonAdim::Belirsiz);
    m.arac("ekrani_gor", json!({}));
    assert_eq!(m.son(), SonAdim::Goruldu);
    // Hic yapilmamis adimi bakmak duzeltmez.
    m.0.fake.with(|w| (w.act_error, w.elements[1].enabled) = (None, false));
    m.arac("tikla", json!({"no": 2}));
    m.arac("ekrani_gor", json!({}));
    assert_eq!(m.son(), SonAdim::Hata);
    // Motora ulasmayan bozuk adim da hatadir; sonraki iyi adim duzeltir.
    assert!(m.arac("tikla", json!({"no": 1, "x": 1})).1);
    assert!(!m.arac("tikla", json!({"no": 1})).1);
    assert_eq!(m.son(), SonAdim::Goruldu);
    // Ekran degismese de sonucu belli isler.
    let m = M::donuk();
    m.tus("ctrl+c");
    assert_eq!(m.son(), SonAdim::Goruldu);
    m.arac("pencere_sec", json!({"pencere": 1}));
    assert_eq!(m.son(), SonAdim::Goruldu);
    m.arac("uygulama_ac", json!({"ad": "hesap"}));
    assert_eq!(m.son(), SonAdim::Etkisiz);
    m.0.fake.with(|w| w.hash += 5);
    m.arac("bekle", json!({"ms": 1}));
    assert_eq!(m.son(), SonAdim::Goruldu, "uygulama gec acildi");
}

#[test]
fn gunluge_yalniz_kod_yazilir() {
    let yol = std::env::temp_dir().join(format!("ajan-fren-{}.jsonl", std::process::id()));
    let _ = std::fs::remove_file(&yol);
    let k = kit_cfg(Config { log_path: Some(yol.clone()), confirm_timeout: Duration::from_secs(1), ..config(Mode::Drive) });
    k.fake.with(|w| w.on_send = Some(Box::new(|w| w.hash -= 1)));
    k.engine.yeni_gorev(Tekrar::Hayir);
    let m = M(k);
    for _ in 0..3 {
        m.arac("yaz", json!({"metin": "gizlisoz"}));
    }
    let t = std::fs::read_to_string(&yol).unwrap();
    let _ = std::fs::remove_file(&yol);
    assert!(t.contains(r#""fren":"tekrar_uyari""#) && t.contains(r#""fren":"tekrar""#) && !t.contains("gizlisoz"), "{t}");
}

#[test]
fn yazmasi_belirsiz_biten_farkli_mesaj_engellenmez() {
    let m = M::whatsapp();
    assert!(!m.mesaj("geliyorum").1);
    m.0.fake.with(|w| {
        w.elements[0].acts = vec![ElementAct::SetValue];
        w.act_error = Some(Error::Timeout);
    });
    m.0.look();
    assert!(m.arac("yaz", json!({"no": 1, "metin": "gelemiyorum"})).1);
    m.0.fake.with(|w| w.act_error = None);
    m.0.look();
    let r = m.tus("enter");
    assert!(!r.1, "{}", r.0);
}

#[test]
fn dosya_okunduktan_sonra_veri_tasiyan_adres_sorulur() {
    let m = M::yeni();
    let uzun = json!({"adres": "https://a.com/?q=icerik"});
    let _ = m.arac("adres_ac", uzun.clone());
    assert_eq!(m.sorulan(), 0, "dosya okunmadan sorulmaz");
    let yol = std::env::current_dir().unwrap().join("Cargo.toml");
    let r = call_direct(&m.0.engine, "dosya_oku", json!({"yol": yol}).as_object().unwrap().clone(), &Cancel::default());
    assert_eq!(r["isError"], false, "{r}");
    let _ = m.arac("adres_ac", json!({"adres": "https://a.com/"}));
    assert_eq!(m.sorulan(), 0, "duz site adresi sorulmaz");
    let _ = m.arac("adres_ac", uzun.clone());
    assert_eq!(m.sorulan(), 1);
    m.0.engine.yeni_gorev(Tekrar::Hayir);
    let _ = m.arac("adres_ac", uzun);
    assert_eq!(m.sorulan(), 1, "yeni istekte sifirlanir");
}

#[test]
fn boslugun_turkce_adi_da_ikinci_kez_gondermez() {
    let m = M::whatsapp();
    assert!(!m.arac("yaz", json!({"metin": "selam"})).1);
    m.0.fake.with(|w| w.focused = Some(w.elements[4].clone()));
    assert!(!m.tus("space").1);
    assert_eq!(m.giden(), 2);
    for t in ["space", "Boşluk"] {
        assert!(m.tus(t).1, "{t}");
    }
    assert_eq!(m.giden(), 2);
}

/// Tiklama yeni bir pencere icerigi getirir.
fn acilan(ad: &'static str) -> M {
    let m = M::yeni();
    m.0.fake.with(|w| {
        w.on_send = Some(Box::new(move |w| {
            w.elements.push(element(40, "text", ad, 300, &[]));
        }))
    });
    m
}

#[test]
fn isi_bitiren_adim_cumlesini_verir_ve_araclari_kapatir() {
    let m = acilan("Haberler");
    m.0.engine.bitis_ac();
    let r = m.arac("tikla", json!({"no": 1, "goruntu": false, "bitince": " Haberleri açtım. "}));
    assert!(!r.1 && r.0.contains("İŞ BİTTİ"), "{r:?}");
    assert_eq!(m.0.engine.bitis().as_deref(), Some("Haberleri açtım."));
    assert_eq!((m.son(), m.giden()), (SonAdim::Goruldu, 1));
    // Ayni modelin gec kalan cagrisi ekrana dokunmaz; yeni turda araclar acilir.
    assert!(m.arac("tikla", json!({"no": 2})).0.contains("İŞ BİTTİ"));
    assert_eq!(m.giden(), 1);
    m.0.engine.bitis_ac();
    assert_eq!(m.0.engine.bitis(), None);
    assert!(!m.arac("tikla", json!({"no": 2})).0.contains("İŞ BİTTİ"));
    assert_eq!(m.giden(), 2);
}

#[test]
fn emin_olunmayan_bitis_modele_doner() {
    let dene = |m: M, ac: bool, a: Value| {
        if ac {
            m.0.engine.bitis_ac();
        }
        let r = m.arac("tikla", a);
        assert!(!r.0.contains("İŞ BİTTİ"), "{r:?}");
        assert_eq!(m.0.engine.bitis(), None, "{r:?}");
    };
    let bitti = || json!({"no": 1, "bitince": "Açtım."});
    dene(M::donuk(), true, bitti());
    // Yalniz pikseller degisti.
    dene(M::yeni(), true, bitti());
    dene(acilan("Dosya bulunamadı"), true, bitti());
    dene(acilan("YÜKLENİYOR…"), true, bitti());
    dene(acilan("SAYFA BULUNAMADI"), true, bitti());
    dene(acilan("x.txt zaten var. Değiştirmek istiyor musunuz?"), true, bitti());
    // Bekleyen yok (dis MCP istemcisi), cumle yok ya da programa yonelik.
    dene(acilan("Haberler"), false, bitti());
    dene(acilan("Haberler"), true, json!({"no": 1}));
    dene(acilan("Haberler"), true, json!({"no": 1, "bitince": "SORU: Hangisi?"}));
    dene(acilan("Haberler"), true, json!({"no": 99, "bitince": "Açtım."}));
}

#[test]
fn gonderilen_mesajda_son_sozu_model_soyler() {
    let m = M::whatsapp();
    m.0.fake.with(|w| w.approve = true);
    m.0.engine.bitis_ac();
    let a = json!({"adimlar": [{"tur":"yaz","metin":"selam"},{"tur":"tus","tuslar":"enter"}], "bitince": "Gönderdim."});
    let r = m.arac("adimlar", a);
    assert!(!r.1, "{r:?}");
    assert_eq!((m.sorulan(), m.0.engine.bitis()), (1, None));
}

#[test]
fn cok_adimda_son_adim_kanitlanmadan_bitmez() {
    let dene = |baslik: Option<&'static str>| {
        let m = M::yeni();
        m.0.fake.with(|w| {
            w.on_send = Some(Box::new(move |w| {
                let n = 40 + w.elements.len() as u32;
                w.elements.push(element(n, "text", "Gündem", 300, &[]));
                if let (Some(b), true) = (baslik, w.sent.last().is_some_and(|s| s.contains("enter"))) {
                    w.win(1).title = b.into();
                }
            }))
        });
        m.0.engine.bitis_ac();
        let r = m.arac("adimlar", json!({"adimlar": [{"tur":"tus","tuslar":"ctrl+t"},{"tur":"yaz","metin":"hava durumu"},{"tur":"tus","tuslar":"enter"}], "bitince": "Aradım."}));
        assert!(!r.1, "{r:?}");
        m.0.engine.bitis()
    };
    assert_eq!(dene(None), None);
    assert_eq!(dene(Some("Hava Durumu - Ara")).as_deref(), Some("Aradım."));
}
