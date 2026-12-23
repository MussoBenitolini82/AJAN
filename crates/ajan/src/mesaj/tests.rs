//! Sahte WhatsApp ile: gercek pencere, fare ya da klavye yok. Risk kapisi gercek olandir.
use super::*;
use std::sync::{Arc, Mutex};

#[path = "../../../motor/tests/ortam/mod.rs"]
mod ortam;
use ortam::{config, element, window, Fake, World};

fn is_(m: &str) -> Option<(Hedef, String, bool)> {
    coz(m).map(|i| (i.hedef, i.metin, i.gonder))
}

#[test]
fn net_mesaj_cumleleri_cozulur() {
    for (m, kisi, metin) in [
        ("WhatsApp'ta Ahmet'e yarın geliyorum yaz", "Ahmet", "yarın geliyorum"),
        ("whatsapp'tan Ahmet'e selam gönder.", "Ahmet", "selam"),
        ("Ahmet'e WhatsApp'tan yarın geliyorum diye yaz", "Ahmet", "yarın geliyorum"),
        ("WhatsApp'ı açıp Ahmet'e yaz ki yarın geliyorum", "Ahmet", "yarın geliyorum"),
        ("WhatsApp'ta Ahmet Yılmaz'a Selam, nasılsın? yaz", "Ahmet Yılmaz", "Selam, nasılsın?"),
        ("WhatsApp'ta Ayşe'ye şunu yaz: raporu sil, sonra beni ara", "Ayşe", "raporu sil, sonra beni ara"),
        ("whatsapp'ta anneme geç kalacağım yaz", "annem", "geç kalacağım"),
        ("whatsapp'ta anneme Ankara'ya gidiyorum yaz", "annem", "Ankara'ya gidiyorum"),
        ("whatsapp'ta ahmete selam yazar mısın", "ahmet", "selam"),
        ("whatsapp'ta ayşeye selam yaz", "ayşe", "selam"),
        ("vatsap'tan bedime iyi geceler gönder", "bedim", "iyi geceler"),
        ("WhatsApp'ta Ahmet'e \"ne zaman geliyorsun?\" yaz", "Ahmet", "ne zaman geliyorsun?"),
        ("WhatsApp'tan Ahmet'e yarın yokum diye mesaj at", "Ahmet", "yarın yokum"),
        ("WhatsApp'ta kendime toplantı saat beşte yaz", "kendim", "toplantı saat beşte"),
        ("WhatsApp'tan kendi numarama toplantı saat beşte gönder", "kendim", "toplantı saat beşte"),
        ("WhatsApp'ta +90 555 111 22 33'e selam yaz", "+90 555 111 22 33", "selam"),
        ("WhatsApp'tan 05551112233 numarasına selam gönder", "05551112233", "selam"),
    ] {
        assert_eq!(is_(m), Some((Hedef::WhatsApp(kisi.into()), metin.into(), true)), "{m}");
    }
}

#[test]
fn uygulamaya_yazma_yalniz_yazar() {
    for (m, ad, metin, gonder) in [
        ("Not Defteri'ne şunu yaz: süt, ekmek", "Not Defteri", "süt, ekmek", false),
        ("Antigravity'ye şunu yaz: testleri çalıştır ve hataları düzelt", "Antigravity", "testleri çalıştır ve hataları düzelt", false),
        ("Claude'a şunu yaz: merhaba ve gönder", "Claude", "merhaba", true),
        ("Claude'a şunu yazıp gönder: merhaba", "Claude", "merhaba", true),
        ("Not Defteri'ni açıp şunu yaz: deneme", "Not Defteri", "deneme", false),
    ] {
        assert_eq!(is_(m), Some((Hedef::Uygulama(ad), metin.into(), gonder)), "{m}");
    }
}

#[test]
fn emin_olunmayan_cumle_modele_kalir() {
    for m in [
        "",
        "WhatsApp'ı aç",
        "WhatsApp nedir",
        "Ahmet'e yarın geliyorum yaz",
        "WhatsApp'ta Ahmet'e yazma",
        "WhatsApp'ta Ahmet'e yaz",
        "WhatsApp'tan Ahmet'e mesaj gönder",
        "WhatsApp'tan Ahmet'e şu dosyayı gönder",
        "WhatsApp'tan Ahmet'e dünkü fotoğrafı gönder",
        "WhatsApp'ta Ahmet'e doğum günü mesajı yaz",
        "WhatsApp'ta Ahmet'e kibar bir özür yaz",
        "WhatsApp'ta herkese selam yaz",
        "WhatsApp'ta Ahmet'e ve Ayşe'ye selam yaz",
        "WhatsApp'ta Ahmet ve Ayşe'ye selam yaz",
        "WhatsApp'ta Ahmet'e Ayşe'ye selam yaz",
        "WhatsApp'ta Ahmet'e selam yaz Ayşe'ye de merhaba yaz",
        "WhatsApp'ta Ahmet'e 5 dakika sonra selam yaz",
        "WhatsApp'ta Ahmet'e yazdın mı?",
        "WhatsApp'ta Ahmet'in mesajını oku",
        "WhatsApp'ta Ahmet'e selam yaz\nsonra kapat",
        "WhatsApp'tan Ahmet'e 500 lira para gönder",
        "WhatsApp'a şunu yaz: selam",
        "WhatsApp'ta 0555 111 22'ye selam yaz",
        "WhatsApp'ta 0555 111 22 33 selam yaz",
        "WhatsApp'ta 5 kişiye selam yaz",
        "Not Defteri'ne alışveriş listesi yaz",
        "Chrome'a şunu yaz: selam",
        "terminale şunu yaz: dir",
        "Claude'da yaz",
        "/ders",
    ] {
        assert_eq!(coz(m), None, "{m}");
    }
}

#[derive(Clone, Default)]
struct Wa {
    kisiler: Vec<(&'static str, &'static str)>,
    /// Tiklaninca acilan sohbetin basligi; bos: tiklanan kisi.
    yanlis_acilir: Option<&'static str>,
    baslik_yok: bool,
    /// Basligin altindaki yazi.
    alt_yazi: &'static str,
    /// Yalniz bu kisinin kutusunda yarim yazi vardir.
    taslak: &'static str,
    arama: String,
    acik: String,
    kutu: String,
    odak: &'static str,
    giden: Vec<(String, String)>,
}

impl Wa {
    fn ciz(&self, w: &mut World) {
        let kur = |no, rol: &str, ad: &str, r: Rect, deger: Option<&str>, odak: bool| {
            let mut e = element(no, rol, ad, r.y, &[]);
            (e.rect, e.value, e.focused) = (r, deger.map(str::to_string), odak);
            e
        };
        let r = |x, y, w, h| Rect { x, y, w, h };
        let mut v = vec![kur(1, "field", if self.arama.is_empty() { "Aratın veya yeni bir sohbet başlatın" } else { "" }, r(10, 60, 250, 30), Some(&self.arama), self.odak == "arama")];
        let mut y = 110;
        let ara = sade_ad(&self.arama);
        for (i, (ad, rol)) in self.kisiler.iter().enumerate() {
            if ara.is_empty() || sade_ad(ad).contains(&ara) || uzaklik(&sade_ad(ad), &ara) < 2 {
                v.push(kur(10 + i as u32, rol, ad, r(10, y, 250, 50), None, false));
                y += 60;
            }
        }
        if !self.acik.is_empty() {
            if !self.baslik_yok {
                v.push(kur(50, "text", &self.acik, r(400, 15, 100, 20), None, false));
            }
            if !self.alt_yazi.is_empty() {
                v.push(kur(53, "text", self.alt_yazi, r(400, 36, 100, 14), None, false));
            }
            // Baslikla ayni metni tasiyan bir balon, baslik yerine gecmemeli.
            v.push(kur(51, "text", "Ahmet", r(400, 300, 100, 20), None, false));
            v.push(kur(52, "field", "Bir mesaj yazın", r(400, 740, 400, 30), Some(&self.kutu), self.odak == "kutu"));
        }
        w.focused = v.iter().find(|e| e.focused).cloned();
        w.elements = v;
    }
    fn oldu(&mut self, s: &str, w: &World) {
        if s == "tus ctrl+f" {
            self.odak = "arama";
        } else if s == "tus enter" && self.odak == "kutu" {
            self.giden.push((self.acik.clone(), std::mem::take(&mut self.kutu)));
        } else if let Some(t) = s.strip_prefix("yaz ") {
            match self.odak {
                "arama" => self.arama = t.into(),
                "kutu" => self.kutu.push_str(t),
                _ => panic!("odaksiz yazi: {t}"),
            }
        } else if let Some(t) = s.strip_prefix("tik ") {
            let (x, y) = t.split_once(' ').unwrap().0.split_once(',').unwrap();
            let e = w.elements.iter().find(|e| e.rect.contains(x.parse().unwrap(), y.parse().unwrap())).unwrap();
            match e.no {
                1 => self.odak = "arama",
                52 => self.odak = "kutu",
                10..50 => {
                    self.acik = self.yanlis_acilir.unwrap_or(&e.name).into();
                    self.kutu = self.taslak.into();
                }
                _ => {}
            }
        }
    }
}

struct Kur {
    fake: Fake,
    e: Engine,
    stop: StopToken,
    wa: Arc<Mutex<Wa>>,
}

fn kur(wa: Wa) -> Kur {
    let fake = Fake(Arc::new(Mutex::new(World::new())));
    let (f, stop) = (Arc::new(fake.clone()), StopToken::new());
    let parts = motor::Parts {
        screen: f.clone(),
        input: f.clone(),
        elements: f.clone(),
        desktop: f.clone(),
        confirm: f,
        risk: Arc::new(guvenlik::assess),
        stop: stop.clone(),
        active: Arc::new(|_| {}),
    };
    let wa = Arc::new(Mutex::new(wa));
    let w2 = wa.clone();
    fake.with(|w| {
        w.windows = vec![window(1, "whatsapp.root.exe", "WhatsApp")];
        w.windows[0].foreground = true;
        wa.lock().unwrap().ciz(w);
        w.on_send = Some(Box::new(move |w| {
            let s = w.sent.last().unwrap().clone();
            let mut a = w2.lock().unwrap();
            a.oldu(&s, w);
            a.ciz(w);
        }));
    });
    Kur { fake, e: Engine::new(parts, config(Mode::Drive)), stop, wa }
}
fn sure() -> Sureler {
    let ms = Duration::from_millis;
    Sureler { acilis: ms(200), oge: ms(250), durulma: ms(20), yokla: ms(5) }
}
impl Kur {
    fn yap(&self, m: &str) -> Sonuc {
        yap(&self.e, &self.stop, &coz(m).unwrap(), sure(), &|_| {})
    }
    fn giden(&self) -> Vec<(String, String)> {
        self.wa.lock().unwrap().giden.clone()
    }
    /// Mesaj metni hicbir kutuya yazilmadi.
    fn dokunulmadi(&self) {
        let s = self.fake.sent();
        assert!(!s.iter().any(|x| x.contains("geliyorum") || x == "tus enter"), "{s:?}");
        assert!(self.giden().is_empty());
    }
}
const M: &str = "WhatsApp'ta Ahmet'e yarın geliyorum yaz";
fn kisiler(l: &[&'static str]) -> Wa {
    Wa { kisiler: l.iter().map(|a| (*a, "row")).collect(), ..Wa::default() }
}

#[test]
fn dogru_kisiye_bir_kez_gonderilir() {
    let k = kur(kisiler(&["Ayşe", "Ahmet", "Ahmet Yılmaz"]));
    assert_eq!(k.yap(M), Sonuc::Bitti("Mesajı “Ahmet” sohbetine gönderdim.".into()));
    assert_eq!(k.giden(), [("Ahmet".to_string(), "yarın geliyorum".to_string())]);
    assert_eq!(k.fake.sent().iter().filter(|s| *s == "tus enter").count(), 1);
    assert!(!k.fake.with(|w| w.asked.is_empty()), "gonderme onaydan gecer");
}

#[test]
fn saatli_satir_ve_dugme_de_taninir() {
    let k = kur(Wa { kisiler: vec![("Ahmet 14:20 tamam görüşürüz", "button")], yanlis_acilir: Some("Ahmet"), ..Wa::default() });
    assert!(matches!(k.yap(M), Sonuc::Bitti(_)));
    assert_eq!(k.giden().len(), 1);
}

#[test]
fn ulke_kodu_farkli_numara_baskasidir() {
    assert_eq!(numara("0555 111 22 33"), numara("+90 555 111 22 33"));
    assert_eq!(numara("5551112233"), numara("0090 555 111 22 33"));
    assert_ne!(numara("+49 1555 1112233"), numara("0555 111 22 33"));
    assert!(numara("Ahmet 0555 111 22 33").is_none());
}

#[test]
fn kendine_ve_numaraya_yalniz_dogru_sohbette_yazilir() {
    const BEN: &str = "+90 555 111 22 33 (Siz)";
    let alt = "Kendinize mesaj gönderin";
    let k = kur(Wa { alt_yazi: alt, ..kisiler(&["Ayşe", BEN]) });
    assert_eq!(k.yap("WhatsApp'ta kendime toplantı saat beşte yaz"), Sonuc::Bitti("Mesajı “kendin” sohbetine gönderdim.".into()));
    assert_eq!(k.giden(), [(BEN.to_string(), "toplantı saat beşte".to_string())]);
    // Adinda "(Siz)" gecen grup kisinin kendisi degildir.
    let k = kur(kisiler(&["Aile (Siz)"]));
    assert!(!matches!(k.yap("WhatsApp'ta kendime yarın geliyorum yaz"), Sonuc::Bitti(m) if m.contains("gönderdim")));
    k.dokunulmadi();
    assert!(eslesir("+90 555 111 22 33", "0555 111 22 33") && eslesir("+90 555 111 22 33 (siz)", "05551112233"));
    assert!(!eslesir("+90 555 111 22 34", "05551112233") && !eslesir("ahmet 05551112233", "05551112233"));
    assert!(!eslesir("ahmet", KENDIM));
    assert_eq!(kutudaki_ad("+90 555 111 22 33 sohbetine bir mesaj yazın").as_deref(), Some("90 555 111 22 33"));
}

#[test]
fn onay_verilmezse_gonderilmez() {
    let k = kur(kisiler(&["Ahmet"]));
    k.fake.with(|w| w.approve = false);
    assert!(matches!(k.yap(M), Sonuc::Bitti(m) if m.starts_with("Onay vermedin.")));
    assert!(k.giden().is_empty());
}

#[test]
fn yanlis_baslikta_yazilmaz() {
    let k = kur(Wa { yanlis_acilir: Some("Ayşe"), ..kisiler(&["Ahmet"]) });
    assert!(!matches!(k.yap(M), Sonuc::Bitti(m) if m.contains("gönderdim")));
    k.dokunulmadi();
    let k = kur(Wa { baslik_yok: true, ..kisiler(&["Ahmet"]) });
    assert!(matches!(k.yap(M), Sonuc::Modele(_)), "sohbetteki balon baslik sayilmaz");
    k.dokunulmadi();
}

#[test]
fn iki_ayni_adda_sorulur() {
    let k = kur(kisiler(&["Ahmet", "ahmet"]));
    assert!(matches!(k.yap(M), Sonuc::Sor { adaylar, soru } if adaylar.is_empty() && soru.contains("2 sohbet")));
    k.dokunulmadi();
    assert!(!k.fake.sent().iter().any(|s| s.starts_with("tik 135")), "satir acilmadi");
}

#[test]
fn yakin_ad_secilmez_sorulur() {
    let k = kur(kisiler(&["Kankam", "Ayşe"]));
    let Sonuc::Sor { soru, adaylar } = k.yap("WhatsApp'ta kandama yarın geliyorum yaz") else { panic!() };
    assert_eq!(adaylar, ["Kankam"]);
    assert!(soru.contains("“Kankam” mi demek istedin?"), "{soru}");
    k.dokunulmadi();
}

#[test]
fn kisi_yoksa_modele_kalir() {
    let k = kur(kisiler(&["Ayşe"]));
    assert!(matches!(k.yap(M), Sonuc::Modele(m) if m.contains("YAZILMADI")));
    k.dokunulmadi();
}

#[test]
fn taslagin_ustune_eklenmez() {
    let k = kur(Wa { taslak: "yarım", ..kisiler(&["Ahmet"]) });
    assert!(matches!(k.yap(M), Sonuc::Bitti(m) if m.contains("yarım kalmış")));
    k.dokunulmadi();
    assert_eq!(k.wa.lock().unwrap().kutu, "yarım");
}

#[test]
fn gorunmez_isaretler_taslak_sayilmaz() {
    let k = |v: &str| {
        let mut e = element(1, "field", "Bir mesaj yazın", 0, &[]);
        e.value = Some(v.into());
        taslak(&e)
    };
    assert_eq!(k("\u{feff}\n"), Some(false));
    assert_eq!(k("Bir mesaj yazın"), Some(false));
    assert_eq!(k("😀"), Some(true));
    assert!(ayni_metin("selam\u{200b} ", "selam") && !ayni_metin("selam x", "selam"));
}

#[test]
fn oge_yoksa_hicbir_tusa_basilmaz() {
    let k = kur(kisiler(&["Ahmet"]));
    k.fake.with(|w| w.elements.clear());
    assert!(matches!(k.yap(M), Sonuc::Modele(m) if m.contains("öğeleri okunamadı")));
    assert!(k.fake.sent().is_empty());
}

/// Her adimdan sonra durdurma: hicbir yerde gonderim olmaz.
#[test]
fn durdurulunca_gonderilmez() {
    let tam = kur(kisiler(&["Ahmet"]));
    tam.yap(M);
    let n = tam.fake.sent().len();
    for dur in 1..n {
        for gorev in [false, true] {
            let mut k = kur(kisiler(&["Ahmet"]));
            let hepsi = k.stop.clone();
            if gorev {
                k.stop = hepsi.alt();
            }
            let (st, wa) = (k.stop.clone(), k.wa.clone());
            k.fake.with(|w| {
                w.on_send = Some(Box::new(move |w| {
                    let s = w.sent.last().unwrap().clone();
                    let mut a = wa.lock().unwrap();
                    a.oldu(&s, w);
                    a.ciz(w);
                    if w.sent.len() == dur {
                        st.stop();
                    }
                }));
            });
            assert_eq!(k.yap(M), Sonuc::Durduruldu, "{dur}");
            assert!(k.giden().is_empty() && k.fake.sent().len() == dur, "{dur}: {:?}", k.fake.sent());
        }
    }
}

#[test]
fn gonderildigi_gorulemezse_yinelenmez() {
    let k = kur(kisiler(&["Ahmet"]));
    let wa = k.wa.clone();
    k.fake.with(|w| {
        w.on_send = Some(Box::new(move |w| {
            let s = w.sent.last().unwrap().clone();
            let mut a = wa.lock().unwrap();
            a.oldu(&s, w);
            a.ciz(w);
            if s == "tus enter" {
                w.elements.clear();
            }
        }));
    });
    assert!(matches!(k.yap(M), Sonuc::Bitti(m) if m.contains("Yeniden göndermedim")));
    assert_eq!(k.fake.sent().iter().filter(|s| *s == "tus enter").count(), 1);
}

fn defter(deger: &'static str) -> Kur {
    let k = kur(Wa::default());
    k.fake.with(|w| {
        w.windows = vec![window(1, "notepad.exe", "Not")];
        w.windows[0].foreground = true;
        let mut e = element(1, "document", "Metin düzenleyici", 50, &[]);
        (e.value, e.focused) = (Some(deger.into()), true);
        w.focused = Some(e.clone());
        w.elements = vec![e];
        w.on_send = None;
    });
    k
}

#[test]
fn not_defterine_yazilir_enter_basilmaz() {
    let k = defter("");
    assert_eq!(k.yap("Not Defteri'ne şunu yaz: süt"), Sonuc::Bitti("Not Defteri içine yazdım.".into()));
    assert_eq!(k.fake.sent(), ["tus ctrl+end", "yaz süt"]);
    let k = defter("eski");
    k.yap("Not Defteri'ne şunu yaz: süt");
    assert_eq!(k.fake.sent(), ["tus ctrl+end", "yaz \n", "yaz süt"], "var olan yazi ezilmez");
}

#[test]
fn kapali_uygulama_acilir_acik_olan_one_gelir() {
    let k = defter("");
    let c = Cancel::default();
    one_getir(&k.e, "Not Defteri", &c).unwrap();
    assert!(k.fake.sent().is_empty(), "zaten onde");
    k.fake.with(|w| {
        w.windows[0].foreground = false;
        w.front = None;
    });
    one_getir(&k.e, "Not Defteri", &c).unwrap();
    one_getir(&k.e, "WhatsApp", &c).unwrap();
    assert_eq!(k.fake.sent(), ["one 1", "ac WhatsApp"]);
    k.stop.stop();
    assert!(one_getir(&k.e, "Spotify", &c).is_err());
    assert_eq!(k.fake.sent().len(), 2);
}

#[test]
fn gonderme_denen_mesaj_modelsiz_gitmez() {
    for m in [
        "WhatsApp'ta Ahmet'e şunu yaz ama gönderme: yarın geliyorum",
        "WhatsApp'ta Ahmet'e şunu yaz: yarın geliyorum ama gönderme",
        "Ahmet'e WhatsApp'tan yarın geliyorum yaz, göndermeden bırak",
        "WhatsApp'ta Ahmet'e taslak olarak şunu yaz: yarın geliyorum",
        "Claude'a şunu yaz ama yollama: merhaba",
    ] {
        assert!(coz(m).is_none(), "{m}");
    }
}
