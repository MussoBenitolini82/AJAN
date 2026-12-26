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
fn iki_yonelmeli_ad_ve_dikte_sonu() {
    // "merve yılmaz" mi, "merv" mi belli degil: yanlis kisiye bozuk metin gitmesin.
    for m in ["WhatsApp'ta merve yılmaza selam yaz", "WhatsApp'ta fatma kayaya selam yaz", "WhatsApp'ta merhaba selam yaz"] {
        assert_eq!(coz(m), None, "{m}");
    }
    for (m, metin) in [
        ("WhatsApp'ta ahmete evde kaldım yaz", "evde kaldım"),
        ("WhatsApp'ta ahmete gelme bugün yaz", "gelme bugün"),
        ("WhatsApp'ta Ahmet'e şunu yaz: yarın beni ara lütfen", "yarın beni ara lütfen"),
        ("WhatsApp'ta Ahmet'e şunu yaz: ne zaman ?", "ne zaman ?"),
        ("WhatsApp'ta Ahmet'e yarın geliyorum yaz lütfen .", "yarın geliyorum"),
    ] {
        assert_eq!(coz(m).unwrap().metin, metin, "{m}");
    }
    assert_eq!(is_("WhatsApp'ta ayşe demire selam yaz").unwrap().0, Hedef::WhatsApp("ayşe demir".into()), "unlu uyumu ilk sozcugu ekli saydirmaz");
    let b = coz("Not Defteri'ne şunu yazıp gönder: deneme").unwrap();
    assert!(!b.gonder && b.metin == "deneme", "belgede gonderilecek yer yok");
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
    /// Alttaki balonlar, eskiden yeniye: metin ve bizden gidip gitmedigi.
    balonlar: Vec<(&'static str, bool)>,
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
            for (i, (m, bizden)) in self.balonlar.iter().enumerate() {
                v.push(kur(60 + i as u32, "text", m, r(if *bizden { 640 } else { 400 }, 330 + 30 * i as i32, 160, 20), None, false));
            }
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
                    let once = std::mem::replace(&mut self.acik, self.yanlis_acilir.unwrap_or(&e.name).into());
                    // Acik sohbet yeniden secilince yarim yazi yerinde kalir.
                    if once != self.acik {
                        self.kutu = self.taslak.into();
                    }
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
    kur_riskli(wa, Arc::new(guvenlik::assess))
}
fn kur_riskli(wa: Wa, risk: motor::RiskFn) -> Kur {
    let fake = Fake(Arc::new(Mutex::new(World::new())));
    let (f, stop) = (Arc::new(fake.clone()), StopToken::new());
    let parts = motor::Parts {
        screen: f.clone(),
        input: f.clone(),
        elements: f.clone(),
        desktop: f.clone(),
        confirm: f,
        risk,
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
        self.kaldigi_yerden(m, Asama::Once)
    }
    fn kaldigi_yerden(&self, m: &str, a: Asama) -> Sonuc {
        yap(&self.e, &self.stop, &coz(m).unwrap(), a, sure(), &|_| {})
    }
    /// `n`inci girdiden sonra kullanici fareye dokunur; `yarim`: metnin ancak bu kadari kutuya gecmistir.
    fn dokun(&self, n: usize, yarim: Option<&'static str>) {
        let (st, wa) = (self.stop.clone(), self.wa.clone());
        self.fake.with(|w| {
            w.on_send = Some(Box::new(move |w| {
                let s = w.sent.last().unwrap().clone();
                let mut a = wa.lock().unwrap();
                a.oldu(&s, w);
                if w.sent.len() == n {
                    if let Some(y) = yarim {
                        a.kutu = y.into();
                    }
                    st.pause();
                }
                a.ciz(w);
            }));
        });
    }
    fn say(&self, girdi: &str) -> usize {
        self.fake.sent().iter().filter(|s| *s == girdi).count()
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
fn gun_adi_soyadsa_ad_kesilmez() {
    assert_eq!(satir_adi("Ali Cuma 14:20 selam"), "ali cuma");
    assert_eq!(satir_adi("Ali Cuma selam"), "ali");
    assert_eq!(onizlemesiz("Ali Cuma 14:20 gizli"), "Ali Cuma");
}

#[test]
fn mesaj_sonuclari_sohbet_sayilmaz() {
    let mut w = World::new();
    let oge = |no, rol: &str, ad: &str, y| {
        let mut e = element(no, rol, ad, y, &[]);
        e.rect = Rect { x: 10, y, w: 250, h: 40 };
        e
    };
    w.elements = vec![
        oge(1, "row", "Ahmet", 110),
        oge(2, "text", "Mesajlar", 200),
        oge(3, "row", "Ahmet", 250),
        oge(4, "text", "Diğer kişiler", 500),
        oge(5, "row", "🚀 Ahmet Kaya 14:20 selam", 550),
    ];
    let o = Observation {
        id: 1, frame: None, view: None, elements: w.elements, window: None, unchanged: false, notes: vec![], timing: Default::default(),
    };
    let arama = Rect { x: 10, y: 60, w: 250, h: 30 };
    assert_eq!(adaylar(&o, arama, "ahmet").iter().map(|e| e.no).collect::<Vec<_>>(), [1]);
    assert_eq!(sohbet_adlari(&o, arama), ["Ahmet", "Diğer kişiler", "🚀 Ahmet Kaya"]);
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
    for m in ["Ahmet'e değil Mehmet'e selam yaz", "anneme değil, Ahmet'e selam yaz", "Ahmet'e veya Mehmet'e selam yaz", "Ahmet'e ya da Mehmet'e selam yaz"] {
        assert!(coz(&format!("WhatsApp'ta {m}")).is_none(), "{m}");
    }
    assert!(coz("WhatsApp'ta Ahmet'e yarın değil öbür gün gelirim yaz").is_some());
    assert!(eslesir("+90 555 111 22 33", "0555 111 22 33") && eslesir("+90 555 111 22 33 (siz)", "05551112233"));
    assert!(!eslesir("+90 555 111 22 34", "05551112233") && !eslesir("ahmet 05551112233", "05551112233"));
    assert!(!eslesir("ahmet", KENDIM));
    assert_eq!(kutudaki_ad("+90 555 111 22 33 sohbetine bir mesaj yazın").as_deref(), Some("+90 555 111 22 33"));
}

#[test]
fn onayda_ekran_degisirse_yeniden_dogrulanip_bir_kez_gider() {
    /// Sahte onay kancasi bir kez calisir; `kac` onay boyunca kendini yeniden kurar.
    fn degisen(kac: usize) -> ortam::Hook {
        Box::new(move |w| {
            w.windows[0].title = format!("({kac}) WhatsApp");
            if kac > 1 {
                w.on_confirm = Some(degisen(kac - 1));
            }
        })
    }
    for (kac, gider) in [(1, true), (2, true), (99, false)] {
        // Kutunun adi henuz yuklenmemisken yazmak da onaya gider.
        let k = kur_riskli(
            kisiler(&["Ahmet"]),
            Arc::new(|a, c| match a {
                Action::Type { text } if text.contains("geliyorum") => ortak::Risk::Confirm("yazma".into()),
                Action::Key { .. } => ortak::Risk::Allow,
                _ => guvenlik::assess(a, c),
            }),
        );
        k.fake.with(|w| {
            w.approve = true;
            w.on_confirm = Some(degisen(kac));
        });
        let s = k.yap(M);
        if gider {
            assert!(matches!(&s, Sonuc::Bitti(m) if m.contains("gönderdim")), "{kac}: {s:?}");
            assert_eq!(k.giden(), [("Ahmet".to_string(), "yarın geliyorum".to_string())]);
        } else {
            assert!(matches!(&s, Sonuc::Modele(_)), "{s:?}");
            k.dokunulmadi();
        }
    }
}

#[test]
fn ret_sirasinda_dokunulsa_da_onay_yeniden_sorulmaz() {
    let k = kur(kisiler(&["Ahmet"]));
    let s = k.stop.clone();
    k.fake.with(|w| {
        w.approve = false;
        w.on_confirm = Some(Box::new(move |_| {
            s.pause();
            s.clear_pause();
        }));
    });
    let son = surdurerek_yap(&k.e, &k.stop, &coz(M).unwrap(), Asama::Once, sure(), &|_| {});
    assert!(matches!(&son, Sonuc::Bitti(m) if m.starts_with("Onay vermedin.")), "{son:?}");
    assert!(k.giden().is_empty());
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

/// Her adimda dokunulur, sonra surdurulur: mesaj tam bir kez gider ya da sorulur, asla iki kez gitmez.
#[test]
fn dokununca_kesilir_devam_edince_bir_kez_gider() {
    let tam = kur(kisiler(&["Ahmet"]));
    tam.yap(M);
    let sira = tam.fake.sent();
    for n in 1..=sira.len() {
        let k = kur(kisiler(&["Ahmet"]));
        k.dokun(n, None);
        let son = k.yap(M);
        k.stop.clear_pause();
        if n == sira.len() {
            // Enter gitmisti: is bitmistir, yeniden baslamaz.
            assert!(matches!(&son, Sonuc::Bitti(m) if m.contains("Yeniden göndermedim")), "{son:?}");
            assert_eq!(k.giden().len(), 1);
            continue;
        }
        let Sonuc::Kesildi(asama, m) = son else { panic!("{n}: {son:?}") };
        assert_eq!(asama == Asama::Yazildi, sira[n - 1].starts_with("yaz yarın"), "{n}: {asama:?}");
        assert_eq!(asama == Asama::Once, m.contains("Mesaj yazılmadı"), "{m}");
        assert!(k.giden().is_empty());
        let r = k.kaldigi_yerden(M, asama);
        assert!(matches!(&r, Sonuc::Bitti(m) if m.contains("gönderdim")), "{n}: {r:?}");
        assert_eq!(k.giden(), [("Ahmet".to_string(), "yarın geliyorum".to_string())], "{n}");
        assert_eq!(k.say("yaz yarın geliyorum"), 1, "metin ikinci kez yazilmaz: {:?}", k.fake.sent());
    }
}

/// Hangi adimda dokunulursa dokunulsun, el cekilince mesaj kendiliginden ve tam bir kez gider.
#[test]
fn el_cekilince_kendiliginden_surer_bir_kez_gider() {
    let tam = kur(kisiler(&["Ahmet"]));
    tam.yap(M);
    for n in 1..=tam.fake.sent().len() {
        let k = kur(kisiler(&["Ahmet"]));
        k.dokun(n, None);
        let (s, bitti) = (k.stop.clone(), std::sync::atomic::AtomicBool::new(false));
        std::thread::scope(|t| {
            t.spawn(|| {
                while !bitti.load(std::sync::atomic::Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(30));
                    s.clear_pause();
                }
            });
            let son = surdurerek_yap(&k.e, &k.stop, &coz(M).unwrap(), Asama::Once, sure(), &|_| {});
            bitti.store(true, std::sync::atomic::Ordering::SeqCst);
            assert!(matches!(&son, Sonuc::Bitti(_)), "{n}: {son:?}");
        });
        assert_eq!(k.giden(), [("Ahmet".to_string(), "yarın geliyorum".to_string())], "{n}");
        assert_eq!(k.say("yaz yarın geliyorum"), 1, "{n}: metin ikinci kez yazilmaz");
    }
}

#[test]
fn yarim_yazilan_metin_tamamlanir() {
    let k = kur(kisiler(&["Ahmet"]));
    k.wa.lock().unwrap().taslak = "yarın gel";
    assert!(matches!(k.kaldigi_yerden(M, Asama::Yazildi), Sonuc::Bitti(m) if m.contains("gönderdim")));
    assert_eq!(k.giden(), [("Ahmet".to_string(), "yarın geliyorum".to_string())]);
    assert_eq!((k.say("yaz iyorum"), k.say("yaz yarın geliyorum")), (1, 0));
    // Zengin metin kutusu degerin sonuna satir sonu ekler.
    let k = kur(kisiler(&["Ahmet"]));
    k.wa.lock().unwrap().taslak = "yarın gel\n";
    k.kaldigi_yerden(M, Asama::Yazildi);
    assert_eq!((k.say("yaz iyorum"), k.say("yaz yarın geliyorum")), (1, 0));
    // Kutudaki yazi bizim degilse dokunulmaz.
    for t in ["başka bir taslak", "yarın geliyorum ama"] {
        let k = kur(kisiler(&["Ahmet"]));
        k.wa.lock().unwrap().taslak = t;
        assert!(matches!(k.kaldigi_yerden(M, Asama::Yazildi), Sonuc::Bitti(m) if m.contains("yarım kalmış bir mesaj var")), "{t}");
        k.dokunulmadi();
    }
    // Yeni iste ayni taslak yine kullanicinindir.
    let k = kur(kisiler(&["Ahmet"]));
    k.wa.lock().unwrap().taslak = "yarın gel";
    assert!(matches!(k.yap(M), Sonuc::Bitti(m) if m.contains("yarım kalmış bir mesaj var")));
    k.dokunulmadi();
}

#[test]
fn gidip_gitmedigi_belirsizse_sorulur_gorunuyorsa_yinelenmez() {
    for a in [Asama::Yazildi, Asama::Enter] {
        let k = kur(kisiler(&["Ahmet"]));
        assert!(matches!(k.kaldigi_yerden(M, a), Sonuc::Teyit(m) if m.contains("Baştan yazayım mı?")), "{a:?}");
        k.dokunulmadi();
        let gorulen = |b: &[(&'static str, bool)]| {
            let k = kur(Wa { balonlar: b.to_vec(), ..kisiler(&["Ahmet"]) });
            let r = k.kaldigi_yerden(M, a);
            assert!(k.giden().is_empty() && k.say("tus enter") == 0 && k.say("yaz yarın geliyorum") == 0, "{b:?}");
            r
        };
        let var = Sonuc::Bitti("Mesaj “Ahmet” sohbetinde görünüyor; yeniden göndermedim.".into());
        for b in [
            &[("yarın geliyorum", true)][..],
            &[("eski", true), ("Yarın geliyorum 14:20 Okundu", true), ("14:20", true), ("Okundu", true)],
            // Karsi taraf arada cevap yazmis olabilir.
            &[("yarın geliyorum", true), ("tamam", false)],
        ] {
            assert_eq!(gorulen(b), var, "{a:?} {b:?}");
        }
        for b in [
            &[("yarın geliyorum", false)][..],
            &[("yarın geliyorum", true), ("vazgeçtim", true)],
            &[("yarın geliyorum", true), ("👍", true)],
            &[("yarın geliyorum mu dedim", true)],
            &[("belki yarın geliyorum", true)],
            &[("yarın geliyorumdur", true)],
        ] {
            assert!(matches!(gorulen(b), Sonuc::Teyit(_)), "{a:?} {b:?}");
        }
    }
}

#[test]
fn surdururken_dogrulanamayan_is_modele_yazilmadi_diye_gitmez() {
    let k = kur(Wa { baslik_yok: true, ..kisiler(&["Ahmet"]) });
    assert!(matches!(k.kaldigi_yerden(M, Asama::Yazildi), Sonuc::Bitti(m) if m.contains("İkinci kez yazmadım")));
    k.dokunulmadi();
    // Ikinci kez dokunulursa asama geriye dusmez.
    let k = kur(kisiler(&["Ahmet"]));
    k.dokun(1, None);
    assert!(matches!(k.kaldigi_yerden(M, Asama::Enter), Sonuc::Kesildi(Asama::Enter, m) if m.contains("belli değil")));
}

#[test]
fn belgeye_ikinci_kez_yazilmaz() {
    let k = defter("alışveriş süt");
    assert!(matches!(k.kaldigi_yerden("Not Defteri'ne şunu yaz: süt", Asama::Yazildi), Sonuc::Bitti(m) if m.contains("zaten yazılı")));
    let uzun: &'static str = Box::leak(format!("{}süt", "eski satır ".repeat(40)).into_boxed_str());
    let k = defter(uzun);
    k.fake.with(|w| w.tam_okunur = true);
    assert!(matches!(k.kaldigi_yerden("Not Defteri'ne şunu yaz: süt", Asama::Yazildi), Sonuc::Bitti(m) if m.contains("zaten yazılı")));
    let k = defter("s");
    assert!(matches!(k.kaldigi_yerden("Not Defteri'ne şunu yaz: süt", Asama::Yazildi), Sonuc::Teyit(_)));
    assert!(k.fake.sent().is_empty());
}

#[test]
fn onizleme_ada_karismaz() {
    assert_eq!(onizlemesiz("Ahmet Yılmaz 14:20 gizli söz"), "Ahmet Yılmaz");
    assert_eq!(onizlemesiz("Ayşe dün gizli"), "Ayşe");
    assert_eq!(onizlemesiz("Farklı Kaydet"), "Farklı Kaydet");
    assert_eq!(onizlemesiz("14:20"), "14:20");
}

/// Liste uzun degeri 200 karakterde keser; kesik deger metnin tamami sanilmamali.
#[test]
fn uzun_mesaj_kesik_degerle_tam_sanilmaz() {
    let uzun: String = (0..60).map(|i| format!("sözcük{i} ")).collect::<String>().trim_end().into();
    let m = format!("WhatsApp'ta Ahmet'e şunu yaz: {uzun}");
    let dene = |bas: usize, tam_okunur: bool| {
        let t: &'static str = Box::leak(uzun.chars().take(bas).collect::<String>().into_boxed_str());
        let k = kur(Wa { taslak: t, ..kisiler(&["Ahmet"]) });
        k.fake.with(|w| w.tam_okunur = tam_okunur);
        let r = k.kaldigi_yerden(&m, Asama::Yazildi);
        (k, r)
    };
    let boy = uzun.chars().count();
    for bas in [120, 199, 200, 201, 300, boy] {
        let (k, r) = dene(bas, true);
        assert!(matches!(&r, Sonuc::Bitti(m) if m.contains("gönderdim.")), "{bas}: {r:?}");
        assert_eq!(k.giden(), [("Ahmet".to_string(), uzun.clone())], "{bas}");
        assert_eq!(k.say(&format!("yaz {uzun}")), 0);
    }
    for bas in [120, 201, 300, boy] {
        let (k, r) = dene(bas, false);
        assert!(matches!(&r, Sonuc::Bitti(m) if m.contains("göndermedim")), "{bas}: {r:?}");
        assert!(k.giden().is_empty() && k.say("tus enter") == 0, "{bas}");
    }
    // Sonu degistirilmis uzun taslak bizim degildir.
    let t: &'static str = Box::leak(format!("{} başka bir son", uzun.chars().take(250).collect::<String>()).into_boxed_str());
    let k = kur(Wa { taslak: t, ..kisiler(&["Ahmet"]) });
    assert!(matches!(k.kaldigi_yerden(&m, Asama::Yazildi), Sonuc::Bitti(m) if m.contains("yarım kalmış bir mesaj var")));
    assert!(k.giden().is_empty() && k.wa.lock().unwrap().kutu == t);
    // Yeni iste uzun mesaj eskisi gibi gider.
    for tam_okunur in [true, false] {
        let k = kur(kisiler(&["Ahmet"]));
        k.fake.with(|w| w.tam_okunur = tam_okunur);
        assert!(matches!(k.yap(&m), Sonuc::Bitti(m) if m.contains("gönderdim.")));
        assert_eq!(k.giden(), [("Ahmet".to_string(), uzun.clone())]);
    }
}

/// Soruya verilen "evet" isi bastan baslatir: metin gitmis olabilirken sorulmaz.
#[test]
fn surdururken_kisi_sorusu_gonderilmis_olabileni_unutturmaz() {
    for kisi in [&["Ahmed"][..], &["Ahmet", "ahmet"]] {
        assert!(matches!(kur(kisiler(kisi)).yap(M), Sonuc::Sor { .. }), "{kisi:?}");
        for a in [Asama::Yazildi, Asama::Enter] {
            let k = kur(kisiler(kisi));
            let r = k.kaldigi_yerden(M, a);
            assert!(matches!(&r, Sonuc::Bitti(m) if m.contains("gönderilmiş olabilir") && m.contains("İkinci kez yazmadım")), "{kisi:?} {a:?}: {r:?}");
            k.dokunulmadi();
        }
    }
}
