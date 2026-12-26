//! Sahte mikrofon, sahte yazici ve sahte pencere ile. Risk kapisi gercek olandir.
use super::*;
use std::sync::Mutex;

#[path = "../../../motor/tests/ortam/mod.rs"]
mod ortam;
use ortam::{config, element, window, Fake, World};

fn m(s: &str) -> Oge {
    Oge::Metin(s.into())
}

#[test]
fn acilis_ve_kapanis_sozleri() {
    for s in ["Yazmaya başla.", "yazmaya başla", "Dikteye başla!", "Ajan, dikteye başla", "Lütfen yazmaya başlar mısın?", "söylediklerimi yaz", "/dikte"] {
        assert!(baslat_mi(s), "{s}");
    }
    for s in ["Ada'ya yazmaya başla dedim", "Word'de rapor yazmaya başla", "yaz", "dikte nedir", "yazmaya başladım", "/dikteyi", "", "başla"] {
        assert!(!baslat_mi(s), "{s}");
    }
    for s in ["Bitti.", "bitti", "Yazmayı bitir.", "dikteyi bitir", "Dikteyi kapat"] {
        assert!(bitir_mi(s), "{s}");
    }
    for s in ["Film bitti.", "iş bitti ama yorulduk", "Bitti mi?", "bitti diyebiliriz", "yazmayı bitirdim", "Tamam, bitti", ""] {
        assert!(!bitir_mi(s), "{s}");
    }
}

#[test]
fn metin_icindeki_komutlar() {
    use Oge::*;
    for (s, v) in [
        ("Merhaba. Nasılsın?", vec![m("Merhaba."), m("Nasılsın?")]),
        ("Merhaba. Yeni satır. Nasılsın?", vec![m("Merhaba."), Satir, m("Nasılsın?")]),
        ("Yeni satır, iyi günler.", vec![Satir, m("İyi günler.")]),
        ("Yarın geliyorum, yeni paragraf.", vec![m("Yarın geliyorum."), Satir, Satir]),
        ("Yeni satır.", vec![Satir]),
        ("Son cümleyi sil.", vec![Sil]),
        ("Tabloya yeni satır ekledim.", vec![m("Tabloya yeni satır ekledim.")]),
        ("Son cümleyi sil dedim.", vec![m("Son cümleyi sil dedim.")]),
        ("Yeni satır, yeni satır.", vec![Satir, Satir]),
        ("Oran 3.5 oldu. Dr. Ada geldi.", vec![m("Oran 3.5 oldu."), m("Dr. Ada geldi.")]),
        ("Noktasız bir söz", vec![m("Noktasız bir söz")]),
        ("", vec![]),
    ] {
        assert_eq!(ayir(s), v, "{s}");
    }
}

// ---- Sahte ses ----

const SOZLER: [&str; 12] = [
    "", "Bir.", "İki.", "Üç.", "Film", "bitti.", "Bitti.", "Dur.", "Son cümleyi sil.", "Buraya yaz.", "Yeni satır.", "Dikteyi bitir.",
];

/// Her parca bir sozun numarasini tasir ve 400 ms sessizlikle biter; ceviri numaralari sirayla okur.
fn ses(no: usize) -> Vec<f32> {
    let mut v = vec![no as f32; HZ * 6 / 10];
    v.resize(HZ, 0.0);
    v
}
fn sahte_cevir(pcm: &[f32], _: &AtomicBool) -> Result<String, String> {
    let mut v: Vec<usize> = vec![];
    // Yalniz sessizlik: Whisper boyle seste metin uydurabilir.
    if pcm.iter().all(|x| *x < 0.5) {
        return Ok("Uydurma.".into());
    }
    for c in pcm.chunks(HZ / 10) {
        let n = c[0] as usize;
        if n > 0 && v.last() != Some(&n) {
            v.push(n);
        }
    }
    Ok(v.iter().map(|n| SOZLER[*n]).collect::<Vec<_>>().join(" "))
}

/// `gruplar`: icindeki parcalar arasinda kisa, gruplar arasinda uzun duraksama vardir.
fn konus(gruplar: &[&[usize]], d: &Denetim) -> Vec<f32> {
    let mut hepsi = vec![];
    let sure = Duration::from_secs(1);
    for g in gruplar {
        for no in *g {
            if (d.iptal)() {
                return hepsi;
            }
            let p = ses(*no);
            (d.izle)(Anlik { sure, seviye: 0.8, sessiz: Duration::ZERO, parca: None });
            (d.izle)(Anlik { sure, seviye: 0.05, sessiz: Duration::ZERO, parca: Some(&p) });
            hepsi.extend(p);
        }
        for _ in 0..SESSIZ_TIK {
            (d.izle)(Anlik { sure, seviye: 0.05, sessiz: Duration::ZERO, parca: None });
        }
    }
    hepsi
}

#[derive(Default)]
struct Kagit {
    metin: RefCell<String>,
    yer: Cell<Option<Yer>>,
    tek_satir: bool,
    /// Siradaki yazmalarin sonucu; bitince hepsi tamamdir.
    sonuclar: RefCell<VecDeque<Yazim>>,
    /// Bu kadar yazmadan sonra kullanici baska yere gecer.
    gecis: Cell<Option<usize>>,
    sabitlendi: Cell<u32>,
    /// Yeni yere gecilince eskisinde kalan yazi.
    eski: RefCell<String>,
}
impl Hedef for Kagit {
    fn yer(&self) -> Yer {
        self.yer.get().unwrap_or(Yer::Burada)
    }
    fn ad(&self) -> String {
        "Not".into()
    }
    fn yaz(&self, s: &str) -> Yazim {
        assert_eq!(self.yer(), Yer::Burada, "baska yere yazildi");
        let r = self.sonuclar.borrow_mut().pop_front().unwrap_or(Yazim::Tamam);
        match r {
            Yazim::Tamam => self.metin.borrow_mut().push_str(s),
            Yazim::Kismen(n) => self.metin.borrow_mut().extend(s.chars().take(n)),
            _ => {}
        }
        if let Some(n) = self.gecis.get() {
            self.gecis.set(n.checked_sub(1));
            if n == 1 {
                self.yer.set(Some(Yer::Baska));
            }
        }
        r
    }
    fn cok_satirli(&self) -> bool {
        !self.tek_satir
    }
    fn satir(&self) -> Yazim {
        self.metin.borrow_mut().push('\n');
        Yazim::Tamam
    }
    fn sil(&self, s: &str) -> Silme {
        let mut t = self.metin.borrow_mut();
        match t.strip_suffix(s).map(str::to_string) {
            Some(k) => {
                *t = k;
                Silme::Tamam
            }
            None => Silme::Olmadi(SILINMEDI),
        }
    }
    fn secim_acik(&self) -> bool {
        false
    }
    fn secimi_kapat(&self) -> bool {
        true
    }
    fn bosluk_gerek(&self) -> bool {
        self.metin.borrow().chars().last().is_some_and(|c| !c.is_whitespace())
    }
    fn yeniden_sabitle(&self) -> Result<(), String> {
        self.sabitlendi.set(self.sabitlendi.get() + 1);
        *self.eski.borrow_mut() = self.metin.take();
        self.yer.set(None);
        Ok(())
    }
}

/// Mikrofonu bir kez konusur, sonra sessizlikle kapanir. (son soz, ara sozler)
fn dikte(k: &Kagit, gruplar: &[&[usize]]) -> (String, Vec<String>) {
    let say = RefCell::new(vec![]);
    let son = yurut(
        &Kulak { dinle: &|_, d| Ok(Some(konus(gruplar, d))), cevir: &sahte_cevir, bitir: &|| false, dur: &|| false, goster: &|_, _| {} },
        k,
        &|s| say.borrow_mut().push(s.to_string()),
    );
    (son, say.into_inner())
}

#[test]
fn soylenen_sirayla_yazilir_ve_bitti_kapatir() {
    let k = Kagit::default();
    let (son, say) = dikte(&k, &[&[1, 2], &[3], &[6], &[1]]);
    assert_eq!(*k.metin.borrow(), "Bir. İki. Üç.", "bitti'den sonrasi yazilmaz");
    assert_eq!((son.as_str(), say[0].as_str()), ("Dikte bitti.", DURUM));
    // Alandaki yaziya yapismaz.
    let k = Kagit { metin: RefCell::new("Selam".into()), ..Default::default() };
    dikte(&k, &[&[1], &[11]]);
    assert_eq!(*k.metin.borrow(), "Selam Bir.");
}

#[test]
fn cumle_icindeki_bitti_kapatmaz() {
    let k = Kagit::default();
    // "Film … bitti." kisa duraksamayla; ardindan gelen de yazilir.
    let (son, _) = dikte(&k, &[&[4, 5], &[1]]);
    assert_eq!(*k.metin.borrow(), "Film bitti. Bir.");
    assert!(son.contains("ses gelmeyince"), "{son}");
    // Bitmis cumlenin ardindan kisa duraksamayla gelen "bitti" kapatir ve yazilmaz.
    let k = Kagit::default();
    assert_eq!(dikte(&k, &[&[1, 6], &[2]]).0, "Dikte bitti.");
    assert_eq!(*k.metin.borrow(), "Bir.");
}

#[test]
fn dur_hemen_bitirir() {
    let k = Kagit::default();
    assert!(dikte(&k, &[&[7], &[1]]).0.starts_with("Dikte durduruldu."));
    assert_eq!(*k.metin.borrow(), "");
    // Iki Esc: mikrofon da yazma da surmez.
    let durdu = AtomicBool::new(false);
    let son = yurut(
        &Kulak {
            dinle: &|_, d| {
                durdu.store(true, Ordering::SeqCst);
                while !(d.iptal)() {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Ok(None)
            },
            cevir: &sahte_cevir,
            bitir: &|| false,
            dur: &|| durdu.load(Ordering::SeqCst),
            goster: &|_, _| {},
        },
        &k,
        &|_| {},
    );
    assert_eq!(son, "Dikte durduruldu.");
}

#[test]
fn ceviri_yavasken_dinleme_surer_ve_soz_kaybolmaz() {
    let k = Kagit::default();
    let (dinledi, erken) = (AtomicBool::new(false), AtomicBool::new(false));
    let son = yurut(
        &Kulak {
            dinle: &|_, d| {
                let p = konus(&[&[1], &[2], &[3], &[1], &[2]], d);
                dinledi.store(true, Ordering::SeqCst);
                Ok(Some(p))
            },
            cevir: &|p, i| {
                let bas = Instant::now();
                while !dinledi.load(Ordering::SeqCst) && bas.elapsed() < Duration::from_secs(5) {
                    std::thread::sleep(Duration::from_millis(5));
                }
                erken.store(dinledi.load(Ordering::SeqCst), Ordering::SeqCst);
                sahte_cevir(p, i)
            },
            bitir: &|| false,
            dur: &|| false,
            goster: &|_, _| {},
        },
        &k,
        &|_| {},
    );
    assert!(erken.load(Ordering::SeqCst), "ceviri surerken kayit ilerlemedi");
    assert_eq!(*k.metin.borrow(), "Bir. İki. Üç. Bir. İki.");
    assert!(son.contains("ses gelmeyince"));
}

#[test]
fn verilmeyen_kuyruk_ve_hata_oncesi_soz_yazilir() {
    let bitir = AtomicBool::new(false);
    let dene = |sonuc: Result<(), String>| {
        let k = Kagit::default();
        let son = yurut(
            &Kulak {
                dinle: &|_, d| {
                    let mut p = konus(&[&[1]], d);
                    let iki = ses(2);
                    (d.izle)(Anlik { sure: Duration::ZERO, seviye: 0.1, sessiz: Duration::ZERO, parca: Some(&iki) });
                    p.extend(iki);
                    p.extend(ses(3));
                    bitir.store(true, Ordering::SeqCst);
                    sonuc.clone().map(|()| Some(p))
                },
                cevir: &sahte_cevir,
                bitir: &|| bitir.load(Ordering::SeqCst),
                dur: &|| false,
                goster: &|_, _| {},
            },
            &k,
            &|_| {},
        );
        (son, k.metin.into_inner())
    };
    assert_eq!(dene(Ok(())), ("Dikte bitti.".into(), "Bir. İki. Üç.".into()));
    assert_eq!(dene(Err("Mikrofon koptu.".into())), ("Mikrofon koptu. Dikte kapandı.".into(), "Bir. İki.".into()));
}

#[test]
fn cevrilemeyen_parca_soylenir_gecici_hata_yeniden_denenir() {
    for (hata, metin, eksik) in [(1, "Bir.", false), (2, "", true)] {
        let (k, kalan) = (Kagit::default(), Mutex::new(hata));
        let son = yurut(
            &Kulak {
                dinle: &|_, d| Ok(Some(konus(&[&[1]], d))),
                cevir: &|p, i| {
                    let mut n = kalan.lock().unwrap();
                    if *n > 0 {
                        *n -= 1;
                        return Err("bellek doldu".into());
                    }
                    sahte_cevir(p, i)
                },
                bitir: &|| false,
                dur: &|| false,
                goster: &|_, _| {},
            },
            &k,
            &|_| {},
        );
        assert_eq!((k.metin.borrow().as_str(), son.contains("çevrilemedi")), (metin, eksik));
    }
}

fn yazici<'a>(k: &'a Kagit, say: &'a dyn Fn(&str), v: Vec<Oge>) -> Yazici<'a> {
    let mut y = Yazici::yeni(k, say);
    y.al(v);
    y
}
fn hepsini_yaz(y: &mut Yazici) -> Adim {
    loop {
        let a = y.adim();
        if a != Adim::Yapti {
            return a;
        }
    }
}

#[test]
fn baska_pencerede_bekler_donunce_kaldigi_yerden_surer() {
    let (k, soz) = (Kagit { gecis: Cell::new(Some(1)), ..Default::default() }, RefCell::new(vec![]));
    let say = |s: &str| soz.borrow_mut().push(s.to_string());
    let mut y = yazici(&k, &say, vec![m("Bir."), m("İki."), Oge::Satir, m("Üç.")]);
    assert_eq!(hepsini_yaz(&mut y), Adim::Bekle);
    assert!(soz.borrow().is_empty(), "bir anlik gecis haber edilmez");
    std::thread::sleep(GECIS_PAYI + Duration::from_millis(20));
    assert_eq!((hepsini_yaz(&mut y), hepsini_yaz(&mut y)), (Adim::Bekle, Adim::Bekle));
    assert_eq!((k.metin.borrow().as_str(), soz.borrow().len()), ("Bir.", 1));
    assert!(soz.borrow()[0].contains("beklettim"));
    k.yer.set(None);
    assert_eq!(hepsini_yaz(&mut y), Adim::Bos);
    assert_eq!(*k.metin.borrow(), "Bir. İki.\nÜç.");
    assert_eq!(soz.borrow().last().unwrap(), DURUM);
}

#[test]
fn donulmezse_metin_gosterilir() {
    let k = Kagit { yer: Cell::new(Some(Yer::Baska)), ..Default::default() };
    let (son, _) = dikte(&k, &[&[1], &[2], &[6]]);
    assert!(son.starts_with("Dikte bitti.") && son.ends_with("Bir. İki."), "{son}");
    assert_eq!(*k.metin.borrow(), "");
}

#[test]
fn buraya_yaz_yalniz_beklerken_komuttur() {
    let k = Kagit { yer: Cell::new(Some(Yer::Baska)), ..Default::default() };
    dikte(&k, &[&[1], &[9], &[2], &[6]]);
    assert_eq!((k.metin.borrow().as_str(), k.sabitlendi.get()), ("Bir. İki.", 1));
    let k = Kagit::default();
    dikte(&k, &[&[1], &[9], &[6]]);
    assert_eq!((k.metin.borrow().as_str(), k.sabitlendi.get()), ("Bir. Buraya yaz.", 0));
}

#[test]
fn son_cumle_silinir_baskasina_dokunulmaz() {
    let soz = RefCell::new(vec![]);
    let say = |s: &str| soz.borrow_mut().push(s.to_string());
    let k = Kagit { metin: RefCell::new("Eski".into()), ..Default::default() };
    let mut y = yazici(&k, &say, vec![m("Bir."), m("İki."), Oge::Satir]);
    hepsini_yaz(&mut y);
    y.al(vec![Oge::Sil]);
    hepsini_yaz(&mut y);
    assert_eq!(*k.metin.borrow(), "Eski Bir.");
    y.al(vec![m("Üç."), Oge::Sil, m("Dört.")]);
    hepsini_yaz(&mut y);
    assert_eq!(*k.metin.borrow(), "Eski Bir. Dört.", "yazilmamis cumle kuyruktan duser");
    y.al(vec![Oge::Sil]);
    hepsini_yaz(&mut y);
    y.al(vec![Oge::Sil]);
    hepsini_yaz(&mut y);
    y.al(vec![Oge::Sil]);
    hepsini_yaz(&mut y);
    assert_eq!(*k.metin.borrow(), "Eski", "dikteden onceki yazi silinmez");
    assert!(soz.borrow().last().unwrap().contains("Silecek cümle yok"));
    // Kullanici araya elle yazdiysa silinmez.
    y.al(vec![m("Bir.")]);
    hepsini_yaz(&mut y);
    k.metin.borrow_mut().push_str(" elle");
    y.al(vec![Oge::Sil]);
    hepsini_yaz(&mut y);
    assert_eq!(*k.metin.borrow(), "Eski Bir. elle");
}

#[test]
fn yarida_kalan_yazma_ikilenmez() {
    let say = |_: &str| {};
    let k = Kagit { sonuclar: RefCell::new([Yazim::Sonra, Yazim::Kismen(3), Yazim::Tamam, Yazim::Belirsiz].into()), ..Default::default() };
    let mut y = yazici(&k, &say, vec![m("Merhaba dünya."), m("Kayıp."), m("Son.")]);
    while hepsini_yaz(&mut y) == Adim::Bekle {}
    assert_eq!(*k.metin.borrow(), "Merhaba dünya. Son.");
    assert!(y.rapor(&Son::Bitti).contains("yarım kalmış olabilir, bir bak: “Kayıp.”"));
    // Hep basarisizsa sonsuza dek denenmez, metin gosterilir.
    let k = Kagit { sonuclar: RefCell::new((0..20).map(|_| Yazim::Sonra).collect()), ..Default::default() };
    let mut y = yazici(&k, &say, vec![m("Bir.")]);
    let son = (0..10).map(|_| y.adim()).find(|a| *a != Adim::Bekle);
    assert!(matches!(son, Some(Adim::Olmaz(_))) && y.kalan() == "Bir.");
}

#[test]
fn yazilamayan_alanda_mikrofon_birakilir_metin_korunur() {
    let k = Kagit { sonuclar: RefCell::new([Yazim::Olmaz("Olmadı.".into())].into()), ..Default::default() };
    let (son, _) = dikte(&k, &[&[1]]);
    assert!(son.starts_with("Olmadı. Dikte kapandı.") && son.ends_with("\nBir."), "{son}");
}

#[test]
fn tek_satirlik_kutuya_yeni_satir_basilmaz() {
    let soz = RefCell::new(vec![]);
    let say = |s: &str| soz.borrow_mut().push(s.to_string());
    let k = Kagit { tek_satir: true, ..Default::default() };
    hepsini_yaz(&mut yazici(&k, &say, vec![m("Bir."), Oge::Satir, Oge::Satir, m("İki.")]));
    assert_eq!((k.metin.borrow().as_str(), soz.borrow().len()), ("Bir. İki.", 1));
}

#[test]
fn uzun_sessizlik_atilir_kisa_ses_kalir() {
    let mut p = vec![0.0; 5 * HZ];
    p.extend(vec![0.5; HZ]);
    assert_eq!(bas_sessizligi_at(&p).len(), HZ + HZ * 3 / 10);
    let kisa = [vec![0.0; HZ / 2], vec![0.5; HZ]].concat();
    assert_eq!(bas_sessizligi_at(&kisa).len(), kisa.len());
    assert_eq!(bas_sessizligi_at(&[]).len(), 0);
    assert_eq!(bas_sessizligi_at(&vec![0.0; 2 * HZ]).len(), 2 * HZ);
}

// ---- Sahte pencere, gercek motor ----

fn alan(rol: &str, ad: &str, h: i32) -> Element {
    let mut e = element(3, rol, ad, 90, &[ElementAct::SetValue, ElementAct::Focus]);
    (e.rect.h, e.value, e.focused) = (h, Some(String::new()), true);
    e
}

struct Kur {
    fake: Fake,
    e: Engine,
    stop: StopToken,
}

/// Yazilan alana islenir; Shift+Sol secer, Delete secileni siler.
fn kur(exe: &str, baslik: &str, odak: Element) -> Kur {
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
    fake.with(|w| {
        w.approve = false;
        w.windows = vec![window(1, exe, baslik), window(2, "notepad.exe", "Başka")];
        w.windows[0].foreground = true;
        w.elements = vec![odak.clone()];
        w.focused = Some(odak);
        let mut secili = 0;
        w.on_send = Some(Box::new(move |w| {
            let s = w.sent.last().unwrap().clone();
            let f = w.focused.as_mut().unwrap();
            let v = f.value.get_or_insert_default();
            // Secim acikken yazilan, secili metnin yerine gecer.
            if s.starts_with("yaz ") || s.ends_with("enter") {
                let n = v.chars().count() - std::mem::take(&mut secili);
                *v = v.chars().take(n).collect();
            }
            if let Some(t) = s.strip_prefix("yaz ") {
                v.push_str(t);
            } else {
                match s.as_str() {
                    "tus shift+enter" | "tus enter" => v.push('\n'),
                    "tus shift+left" => secili += 1,
                    "tus right" => secili = 0,
                    "tus delete" => {
                        let n = v.chars().count() - std::mem::take(&mut secili);
                        *v = v.chars().take(n).collect();
                    }
                    _ => {}
                }
            }
            let f = f.clone();
            for e in w.elements.iter_mut().filter(|e| e.no == f.no) {
                *e = f.clone();
            }
        }));
    });
    let e = Engine::new(parts, config(Mode::Drive)).with_siradan(Arc::new(guvenlik::siradan));
    Kur { fake, e, stop }
}
impl Kur {
    fn pencere(&self) -> Result<Pencere<'_>, String> {
        self.izinli(&|_| true)
    }
    fn izinli<'a>(&'a self, izin: &'a dyn Fn(&str) -> bool) -> Result<Pencere<'a>, String> {
        let f = Arc::new(self.fake.clone());
        let mut p = Pencere::yeni(&self.e, &self.stop, f.clone(), f, izin)?;
        p.tus_basili = || false;
        // Secili kisim: gonderilen Shift+Sol sayisi kadar son karakter.
        p.pano = Box::new(|bas| {
            assert!(bas());
            let n = self.fake.sent().iter().rev().skip(1).take_while(|s| *s == "tus shift+left").count();
            let v = self.deger();
            Ok(v.chars().skip(v.chars().count() - n).collect())
        });
        Ok(p)
    }
    fn deger(&self) -> String {
        self.fake.with(|w| w.focused.as_ref().unwrap().value.clone().unwrap_or_default())
    }
}

#[test]
fn motorla_yazar_satir_acar_ve_siler() {
    let k = kur("notepad.exe", "Not", alan("document", "Metin düzenleyicisi", 600));
    let p = k.pencere().unwrap();
    assert_eq!(p.yaz("Merhaba dünya."), Yazim::Tamam);
    assert_eq!((p.satir(), p.yaz("İkinci.")), (Yazim::Tamam, Yazim::Tamam));
    assert_eq!(k.deger(), "Merhaba dünya.\nİkinci.");
    assert!(p.bosluk_gerek());
    assert_eq!(p.sil("İkinci."), Silme::Tamam);
    assert_eq!(k.deger(), "Merhaba dünya.\n");
    assert_eq!(p.sil("Yanlış"), Silme::Olmadi(SILINMEDI));
    assert_eq!(k.deger(), "Merhaba dünya.\n");
    assert_eq!(k.fake.sent().last().unwrap(), "tus right");
    assert!(!yaziyor(), "izin yalniz yazarken acik");
}

#[test]
fn sohbette_enter_hic_basilmaz() {
    for exe in ["whatsapp.root.exe", "telegram.exe", "slack.exe", "claude.exe"] {
        let k = kur(exe, "Sohbet", alan("field", "Bir mesaj yazın", 30));
        k.fake.with(|w| w.approve = true);
        let p = k.pencere().unwrap();
        let mut y = yazici_p(&p, vec![m("Selam."), Oge::Satir, Oge::Satir, m("Nasılsın?")]);
        assert_eq!(hepsini_yaz(&mut y), Adim::Bos, "{exe}");
        let s = k.fake.sent();
        assert!(!s.iter().any(|x| x == "tus enter") && s.iter().filter(|x| *x == "tus shift+enter").count() == 2, "{exe} {s:?}");
        // Sorulan her sey siradan: dikte izni onlari kapsar.
        assert!(k.fake.with(|w| w.asked.iter().all(|r| r.siradan)), "{exe}");
    }
}
fn yazici_p<'a>(p: &'a Pencere<'a>, v: Vec<Oge>) -> Yazici<'a> {
    let mut y = Yazici::yeni(p, &|_| {});
    y.al(v);
    y
}

#[test]
fn satir_tusu_yerine_gore_secilir() {
    let t = |exe: &str, rol: &str, ad: &str, h| satir_tusu(&window(1, exe, "Belge"), &alan(rol, ad, h));
    assert_eq!(t("winword.exe", "document", "Sayfa", 600), Some("enter"));
    assert_eq!(t("notepad.exe", "field", "Dosya adı", 24), None);
    assert_eq!(t("whatsapp.exe", "field", "Bir mesaj yazın", 24), Some("shift+enter"));
    assert_eq!(t("whatsapp.exe", "field", "Aratın veya yeni bir sohbet başlatın", 24), None);
    assert_eq!(t("chrome.exe", "field", "Ad", 30), None);
    assert_eq!(t("chrome.exe", "field", "Açıklama", 200), Some("shift+enter"));
    assert_eq!(t("chrome.exe", "combobox", "Ara", 40), None);
}

#[test]
fn korunan_yerlere_dikte_edilmez() {
    let red = |exe: &str, baslik: &str, e: Element, soz: &str| {
        let k = kur(exe, baslik, e);
        let h = k.pencere().err().unwrap_or_else(|| panic!("{exe} {baslik} kabul edildi"));
        assert!(h.contains(soz), "{h}");
        assert!(k.fake.sent().is_empty());
    };
    let d = || alan("field", "Ad", 30);
    red("chrome.exe", "Giriş", Element { password: true, value: None, ..d() }, "Parola");
    red("chrome.exe", "Akbank İnternet Bankacılığı", d(), "Banka");
    red("windowsterminal.exe", "PowerShell", alan("document", "PowerShell", 600), "Buraya dikte yapamam");
    red("consent.exe", "Kullanıcı Hesabı Denetimi", d(), "Yönetici");
    red("notepad.exe", "Not", alan("button", "Kaydet", 30), "tıkla");
    let salt = Element { acts: vec![ElementAct::Focus], ..alan("document", "Bir haber", 600) };
    red("chrome.exe", "Bir haber - Chrome", salt, "tıkla");

    let k = kur("notepad.exe", "Not", d());
    k.fake.with(|w| w.windows[0].elevated = true);
    assert!(k.pencere().is_err());
    let k = kur("chrome.exe", "Hesabım", d());
    k.fake.with(|w| w.doc_url = Some((1, "https://www.akbank.com/giris".into())));
    assert!(k.pencere().is_err_and(|h| h.contains("Banka")));
    let k = kur("chrome.exe", "Form", d());
    k.fake.with(|w| w.windows[0].pid = std::process::id());
    assert!(k.pencere().is_err());
}

#[test]
fn hedef_degisince_yazilmaz() {
    let kutu = || alan("field", "Ada kişisine mesaj yaz", 30);
    type Degis = fn(&mut World);
    let bozan: [Degis; 6] = [
        |w| w.front = Some(2),
        |w| w.focused.as_mut().unwrap().name = "Efe kişisine mesaj yaz".into(),
        |w| w.windows[0].title = "Efe - Slack".into(),
        |w| w.focused.as_mut().unwrap().password = true,
        |w| w.windows[0].start_time = 9,
        |w| {
            let o = w.focused.as_mut().unwrap();
            (o.runtime_id, o.rect.y) = (vec![99], 500);
        },
    ];
    for (i, f) in bozan.iter().enumerate() {
        let k = kur("slack.exe", "Ada - Slack", kutu());
        let p = k.pencere().unwrap();
        k.fake.with(f);
        assert_eq!((p.yer(), p.yaz("gizli söz"), p.satir()), (Yer::Baska, Yazim::Sonra, Yazim::Sonra), "{i}");
        assert!(k.fake.sent().is_empty(), "{i}");
    }
    // Okunmamis sayisi hedefi degistirmez.
    let k = kur("slack.exe", "Ada - Slack", kutu());
    let p = k.pencere().unwrap();
    k.fake.with(|w| w.windows[0].title = "(3) Ada - Slack".into());
    assert_eq!(p.yer(), Yer::Burada);
    // Sohbet disinda ayni yerde yeniden cizilen kutu ayni kutudur; yeri de degistiyse degildir.
    let f = kur("chrome.exe", "Form", alan("field", "Açıklama", 200));
    let r = f.pencere().unwrap();
    f.fake.with(|w| w.focused.as_mut().unwrap().runtime_id = vec![99]);
    assert_eq!((r.yer(), r.yaz("Bir.")), (Yer::Burada, Yazim::Tamam));
    f.fake.with(|w| {
        let o = w.focused.as_mut().unwrap();
        (o.runtime_id, o.rect.y) = (vec![98], 500);
    });
    assert_eq!(r.yer(), Yer::Baska);
    // Baska alana gecip "buraya yaz" deyince orasi da ayni denetimden gecer.
    k.fake.with(|w| w.focused.as_mut().unwrap().password = true);
    assert!(p.yeniden_sabitle().is_err());
    k.fake.with(|w| w.front = Some(2));
    k.fake.with(|w| w.focused.as_mut().unwrap().password = false);
    p.yeniden_sabitle().unwrap();
    assert_eq!(p.yer(), Yer::Burada);
}

#[test]
fn izin_yoksa_dinlenmez_varsa_tek_soru() {
    let k = kur("notepad.exe", "Not", alan("document", "Metin", 600));
    let dinledi = AtomicBool::new(false);
    let kulak = Kulak {
        dinle: &|_, d| {
            dinledi.store(true, Ordering::SeqCst);
            Ok(Some(konus(&[&[1], &[10], &[2], &[6]], d)))
        },
        cevir: &sahte_cevir,
        bitir: &|| false,
        dur: &|| false,
        goster: &|_, _| {},
    };
    let f = || -> (Arc<dyn Elements>, Arc<dyn Desktop>) { (Arc::new(k.fake.clone()), Arc::new(k.fake.clone())) };
    assert!(calistir(&k.e, &k.stop, &kulak, f(), &|_| false, &|_| {}).is_err());
    assert!(!dinledi.load(Ordering::SeqCst) && k.fake.sent().is_empty());
    let soru = Cell::new(0);
    let izin = |ad: &str| {
        assert_eq!(ad, "Not");
        soru.set(soru.get() + 1);
        true
    };
    assert_eq!(calistir(&k.e, &k.stop, &kulak, f(), &izin, &|_| {}).unwrap(), "Dikte bitti.");
    assert_eq!((k.deger().as_str(), soru.get()), ("Bir.\nİki.", 1));
}

#[test]
fn durdurulunca_yazmaz() {
    let k = kur("notepad.exe", "Not", alan("document", "Metin", 600));
    let p = k.pencere().unwrap();
    k.stop.stop();
    assert_eq!(p.yaz("Merhaba."), Yazim::Sonra);
    assert!(k.fake.sent().is_empty());
}

#[test]
fn yazilan_sayisi_hatadan_okunur() {
    assert_eq!(yazilan_sayisi("yazarken pencere degisti (12 karakter yazildi)"), Some(12));
    assert_eq!(yazilan_sayisi("metin yapistirilmadi: hedef panoyu okumadi"), None);
}

// ---- Inceleme bulgulari ----

/// `tus`tan hemen sonra kullanici baska pencereye gecer.
fn tustan_sonra_gec(k: &Kur, tus: &'static str) {
    k.fake.with(|w| {
        let mut asil = w.on_send.take().unwrap();
        let mut oldu = false;
        w.on_send = Some(Box::new(move |w| {
            asil(w);
            if !oldu && w.sent.last().unwrap() == tus {
                oldu = true;
                w.front = Some(2);
            }
        }));
    });
}

#[test]
fn acik_kalan_secimin_ustune_yazilmaz() {
    for tus in ["tus shift+left", "tus ctrl+c"] {
        for buraya in [false, true] {
            let k = kur("notepad.exe", "Not", alan("document", "Metin", 600));
            let p = k.pencere().unwrap();
            let mut y = yazici_p(&p, vec![m("Bir."), m("İki.")]);
            hepsini_yaz(&mut y);
            tustan_sonra_gec(&k, tus);
            y.al(vec![Oge::Sil, m("Üç.")]);
            assert_eq!(hepsini_yaz(&mut y), Adim::Bekle, "{tus}");
            assert!(p.secim_acik());
            k.fake.with(|w| w.front = Some(1));
            if buraya {
                p.yeniden_sabitle().unwrap();
            }
            assert_eq!(hepsini_yaz(&mut y), Adim::Bos, "{tus}");
            assert_eq!(k.deger(), "Bir. İki. Üç.", "{tus} {:?}", k.fake.sent());
        }
    }
}

#[test]
fn secim_yazilacak_soz_olmasa_da_kapatilir() {
    let k = kur("notepad.exe", "Not", alan("document", "Metin", 600));
    let p = k.pencere().unwrap();
    let mut y = yazici_p(&p, vec![m("Bir.")]);
    hepsini_yaz(&mut y);
    tustan_sonra_gec(&k, "tus ctrl+c");
    y.al(vec![Oge::Sil]);
    assert_eq!(hepsini_yaz(&mut y), Adim::Bekle);
    assert!(y.rapor(&Son::Dur).contains("seçili kalmış"));
    k.fake.with(|w| w.front = Some(1));
    assert_eq!(hepsini_yaz(&mut y), Adim::Bos);
    assert!(!p.secim_acik() && k.fake.sent().last().unwrap() == "tus right");
    assert!(!y.rapor(&Son::Dur).contains("seçili"));
    // Tusa hic basilamadiysa acik secim de yoktur.
    k.fake.with(|w| w.front = Some(2));
    assert!(matches!(p.sil("Bir."), Silme::Olmadi(_)) && !p.secim_acik());
}

/// Kutunun adi ve pencere basligi hangi sohbette olunursa olunsun aynidir.
fn sohbet_kur(ad: &str) -> Kur {
    let mut kutu = alan("field", "Bir mesaj yazın", 30);
    kutu.rect = Rect { x: 400, y: 740, w: 400, h: 30 };
    let k = kur("whatsapp.root.exe", "WhatsApp", kutu);
    k.fake.with(|w| w.approve = true);
    sohbet_ac(&k, ad, 3);
    k
}
/// Bos `ad`: baslik okunamiyor.
fn sohbet_ac(k: &Kur, ad: &str, rid: i32) {
    k.fake.with(|w| {
        let kutu = w.focused.as_mut().unwrap();
        kutu.runtime_id = vec![rid];
        let kutu = kutu.clone();
        let yazi = |no, ad: &str, x, y| {
            let mut e = element(no, "text", ad, y, &[]);
            e.rect.x = x;
            e
        };
        // Soldaki liste, uygulama adi, baslik, durum satiri ve bir balon.
        w.elements = vec![yazi(20, "Listedeki biri", 20, 12), yazi(21, "WhatsApp", 400, 5), yazi(25, &rid.to_string(), 400, 8), yazi(23, "çevrimiçi", 400, 40), yazi(24, "Balon", 420, 300), kutu];
        w.elements.retain(|e| !ad.is_empty() || e.no != 23);
        if !ad.is_empty() {
            w.elements.push(yazi(22, ad, 400, 20));
        }
    });
}

#[test]
fn adsiz_kutuda_baska_sohbete_yazilmaz() {
    for rid in [3, 99] {
        let k = sohbet_kur("Ada");
        let p = k.pencere().unwrap();
        assert_eq!(p.yaz("Bir."), Yazim::Tamam);
        sohbet_ac(&k, "Efe", rid);
        assert_eq!(p.yaz(" İki."), Yazim::Sonra, "rid {rid}");
        assert_eq!(p.yer(), Yer::Baska, "rid {rid}: kullaniciya soylenmeli");
        assert_eq!(k.deger(), "Bir.");
        // Ayni sohbete donunce kendiliginden, baska sohbette "buraya yaz" ile surer.
        sohbet_ac(&k, "Ada", rid);
        std::thread::sleep(SOHBET_ARALIGI);
        assert_eq!((p.yer(), p.yaz(" İki.")), (Yer::Burada, Yazim::Tamam), "rid {rid}");
        sohbet_ac(&k, "Efe", rid);
        assert_eq!(p.yaz(" Üç."), Yazim::Sonra);
        p.yeniden_sabitle().unwrap();
        assert_eq!((p.yer(), p.yaz(" Üç.")), (Yer::Burada, Yazim::Tamam));
    }
}

#[test]
fn ayni_sohbette_bosuna_beklenmez() {
    let k = sohbet_kur("Ada");
    let p = k.pencere().unwrap();
    // Mesaj gonderilince kutu yeniden cizilir, durum satiri ve okunmamis sayisi degisir, yeni balon gelir.
    for (rid, durum) in [(3, "yazıyor…"), (40, "son görülme 12:30"), (41, "çevrimiçi")] {
        sohbet_ac(&k, "Ada", rid);
        k.fake.with(|w| {
            w.elements.iter_mut().find(|e| e.no == 23).unwrap().name = durum.into();
            w.elements.iter_mut().find(|e| e.no == 24).unwrap().name = format!("Balon {rid}");
            w.windows[0].title = format!("({rid}) WhatsApp");
        });
        assert_eq!((p.yer(), p.yaz("Bir.")), (Yer::Burada, Yazim::Tamam), "{durum}");
    }
}

#[test]
fn pencere_tasininca_dikte_surer() {
    for (dx, dy) in [(500, 0), (-300, 0), (0, 200), (700, -5)] {
        let k = sohbet_kur("Ada");
        let p = k.pencere().unwrap();
        assert_eq!(p.yaz("Bir."), Yazim::Tamam);
        k.fake.with(|w| {
            let w = &mut *w;
            let yerler = w.elements.iter_mut().map(|e| &mut e.rect).chain(w.focused.as_mut().map(|e| &mut e.rect));
            for r in yerler.chain([&mut w.windows[0].rect]) {
                (r.x, r.y) = (r.x + dx, r.y + dy);
            }
        });
        assert_eq!((p.yer(), p.yaz(" İki.")), (Yer::Burada, Yazim::Tamam), "{dx} {dy}");
    }
}

#[test]
fn kayan_icerik_baslik_sanilmaz() {
    for (exe, baslik, kisi) in [
        ("claude.exe", "Claude", false),
        ("chrome.exe", "Gelen Kutusu - Gmail - Google Chrome", false),
        ("chrome.exe", "ChatGPT - Google Chrome", false),
        ("chrome.exe", "(2) WhatsApp - Google Chrome", true),
        ("ms-teams.exe", "Ada | Microsoft Teams", true),
    ] {
        assert_eq!(kisi_sohbeti(&window(1, exe, baslik)), kisi, "{exe} {baslik}");
    }
    let mut kutu = alan("field", "Yanıtla", 60);
    kutu.rect = Rect { x: 400, y: 740, w: 400, h: 60 };
    let k = kur("claude.exe", "Claude", kutu);
    k.fake.with(|w| w.approve = true);
    sohbet_ac(&k, "İlk paragraf", 3);
    let p = k.pencere().unwrap();
    assert_eq!(p.yaz("Bir."), Yazim::Tamam);
    sohbet_ac(&k, "Kaydırılınca üste gelen paragraf", 3);
    assert_eq!((p.yer(), p.yaz(" İki.")), (Yer::Burada, Yazim::Tamam));
}

#[test]
fn sohbet_basligi_okunamiyorsa_kutu_kimligi_belirler() {
    let k = sohbet_kur("");
    let p = k.pencere().unwrap();
    assert_eq!((p.yer(), p.yaz("Bir.")), (Yer::Burada, Yazim::Tamam));
    sohbet_ac(&k, "", 99);
    assert_eq!((p.yer(), p.yaz(" İki.")), (Yer::Baska, Yazim::Sonra), "emin olunamayan kutu");
    // Baslik biliniyorken okunamaz olursa da beklenir.
    let k = sohbet_kur("Ada");
    let p = k.pencere().unwrap();
    sohbet_ac(&k, "", 3);
    assert_eq!(p.yaz("Bir."), Yazim::Sonra);
    assert!(k.fake.sent().is_empty());
}

#[test]
fn adsiz_belgenin_obur_sekmesine_yazilmaz() {
    let k = kur("notepad.exe", "Adsız - Not Defteri", alan("document", "Metin düzenleyicisi", 600));
    let p = k.pencere().unwrap();
    k.fake.with(|w| w.focused.as_mut().unwrap().runtime_id = vec![99]);
    assert_eq!((p.yer(), p.yaz("Bir.")), (Yer::Baska, Yazim::Sonra));
    // Ayni sekmede baslik, yazilan ilk satira gore degisir.
    k.fake.with(|w| {
        w.focused.as_mut().unwrap().runtime_id = vec![3];
        w.windows[0].title = "*Merhaba - Not Defteri".into();
    });
    assert_eq!(p.yaz("Bir."), Yazim::Tamam);
}

fn gurultu(n: usize, guc: f32, tohum: &mut u32) -> Vec<f32> {
    (0..n)
        .map(|_| {
            *tohum = tohum.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            ((*tohum >> 16) as f32 / 32_768.0 - 1.0) * guc
        })
        .collect()
}

/// Ham ses: konusma + 400 ms sessizlik (parca), sonra `son` kadar kuyruk.
fn kuyruk(taban: f32, son: &[f32], t: &mut u32) -> Option<Vec<Vec<f32>>> {
    let mut parca = gurultu(HZ, 0.05, t);
    parca.extend(gurultu(HZ * 4 / 10, taban, t));
    let mut g = Grup::default();
    g.anlik(&Anlik { sure: Duration::ZERO, seviye: 0.1, sessiz: Duration::ZERO, parca: Some(&parca) });
    assert!(g.al().is_some());
    g.bitir(&[&parca[..], son].concat())
}

#[test]
fn kapanistaki_sessizlik_cevrilmez_kisik_soz_kalir() {
    let mut t = 7;
    for taban in [0.0, 0.0008, 0.004, 0.02] {
        let sessiz = gurultu(HZ * 6 / 10, taban, &mut t);
        assert_eq!(kuyruk(taban, &sessiz, &mut t), None, "{taban}");
        // Tek tikirti soz degildir.
        let mut tik = sessiz.clone();
        tik[4000..4400].copy_from_slice(&gurultu(400, 0.3, &mut t));
        assert_eq!(kuyruk(taban, &tik, &mut t), None, "{taban}");
        // Gurultunun az ustunde, 160 ms'lik kisa ve kisik soz.
        let mut soz = sessiz.clone();
        let guc = (taban * 2.5).max(0.003);
        soz[5000..7560].copy_from_slice(&gurultu(2560, guc, &mut t));
        assert_eq!(kuyruk(taban, &soz, &mut t), Some(vec![soz.clone()]), "{taban}");
    }
    // Duraksama hic olmadiysa kaydi baslatan soz oldugu gibi katilir.
    let soz = gurultu(HZ, 0.004, &mut t);
    assert_eq!(Grup::default().bitir(&soz), Some(vec![soz.clone()]));
}

#[test]
fn dugmeyle_kapanista_uydurma_yazilmaz() {
    let (k, bitir) = (Kagit::default(), AtomicBool::new(false));
    let son = yurut(
        &Kulak {
            dinle: &|_, d| {
                let mut p = konus(&[&[1]], d);
                p.extend(vec![0.0; HZ * 6 / 10]);
                bitir.store(true, Ordering::SeqCst);
                Ok(Some(p))
            },
            cevir: &sahte_cevir,
            bitir: &|| bitir.load(Ordering::SeqCst),
            dur: &|| false,
            goster: &|_, _| {},
        },
        &k,
        &|_| {},
    );
    assert_eq!((son.as_str(), k.metin.borrow().as_str()), ("Dikte bitti.", "Bir."));
}

#[test]
fn ham_kisik_seste_de_bastaki_sessizlik_atilir() {
    let mut t = 3;
    let mut p = gurultu(5 * HZ, 0.002, &mut t);
    p.extend(gurultu(HZ, 0.02, &mut t));
    let n = bas_sessizligi_at(&p).len();
    assert!((HZ..HZ * 14 / 10).contains(&n), "{n}");
}

#[test]
fn baslik_ve_ad_rakamiyla_birlikte_karsilastirilir() {
    let ayni = |exe: &str, a: &str, b: &str| {
        let (e, x, y) = (alan("field", "Mesaj yaz", 30), window(1, exe, a), window(1, exe, b));
        ayni_alan(&x, &e, &y, &e)
    };
    for (a, b) in [("+90 555 111 22 33 - WhatsApp", "+90 555 111 22 34 - WhatsApp"), ("Grup 1", "Grup 2"), ("(2) Grup 1", "(2) Grup 2"), ("Grup (1)", "Grup (2)")] {
        assert!(!ayni("whatsapp.exe", a, b), "{a} / {b}");
    }
    for (a, b) in [("WhatsApp", "(3) WhatsApp"), ("(3) Grup 1", "(12) Grup 1"), ("● Grup 1", "Grup 1"), ("[4] Grup 1", "Grup 1"), ("WhatsApp (3)", "WhatsApp"), ("(99+) Ada", "Ada")] {
        assert!(ayni("whatsapp.exe", a, b), "{a} / {b}");
    }
    // Sohbette alan "document" olsa da adi degisince baska alandir.
    let (w, a, b) = (window(1, "slack.exe", "Slack"), alan("document", "Grup 1 mesajı", 30), alan("document", "Grup 2 mesajı", 30));
    assert!(ayni_alan(&w, &a, &w, &a) && !ayni_alan(&w, &a, &w, &b));
}

#[test]
fn buraya_yaz_yeni_pencerede_izin_ister() {
    let k = kur("notepad.exe", "Not", alan("document", "Metin", 600));
    let (sorulan, evet) = (RefCell::new(vec![]), Cell::new(false));
    let izin = |ad: &str| {
        sorulan.borrow_mut().push(ad.to_string());
        evet.get()
    };
    let p = k.izinli(&izin).unwrap();
    assert!(p.yeniden_sabitle().is_ok() && sorulan.borrow().is_empty(), "ayni pencere sorulmaz");
    k.fake.with(|w| w.front = Some(2));
    assert!(p.yeniden_sabitle().is_err_and(|m| m.contains("İzin")));
    assert_eq!((p.yer(), p.ad().as_str()), (Yer::Baska, "Not"), "izinsiz pencere sabitlenmez");
    evet.set(true);
    p.yeniden_sabitle().unwrap();
    assert_eq!((p.yer(), p.ad().as_str()), (Yer::Burada, "Başka"));
    k.fake.with(|w| w.front = Some(1));
    p.yeniden_sabitle().unwrap();
    assert_eq!(*sorulan.borrow(), ["Başka", "Başka"], "izin verilen pencereye donus sorulmaz");
}

#[test]
fn hic_yazilmayan_parca_sonsuza_dek_denenmez() {
    let k = Kagit { sonuclar: RefCell::new((0..50).map(|_| Yazim::Kismen(0)).collect()), ..Default::default() };
    let mut y = yazici(&k, &|_| {}, vec![m("Bir.")]);
    let son = (0..10).map(|_| y.adim()).find(|a| matches!(a, Adim::Olmaz(_)));
    assert!(son.is_some() && y.kalan() == "Bir.");
}

#[test]
fn yarim_cumle_yeni_yerde_surunce_gecmis_dogru_kalir() {
    let k = Kagit { sonuclar: RefCell::new([Yazim::Kismen(8)].into()), gecis: Cell::new(Some(1)), ..Default::default() };
    let mut y = yazici(&k, &|_| {}, vec![m("Merhaba dünya.")]);
    assert_eq!(hepsini_yaz(&mut y), Adim::Bekle);
    y.buraya("Buraya yaz.".into());
    assert_eq!(hepsini_yaz(&mut y), Adim::Bos);
    assert_eq!((k.eski.borrow().as_str(), k.metin.borrow().as_str()), ("Merhaba ", "dünya."));
    y.al(vec![Oge::Sil, m("Ada.")]);
    assert_eq!(hepsini_yaz(&mut y), Adim::Bos);
    assert_eq!(*k.metin.borrow(), "Ada.", "yalniz yeni yere yazilan silinir");
}

#[test]
fn mesgulken_buraya_yaz_yutulmaz() {
    let k = Kagit::default();
    let mut y = yazici(&k, &|_| {}, vec![m("Bir.")]);
    hepsini_yaz(&mut y);
    k.yer.set(Some(Yer::Mesgul));
    y.buraya("Buraya yaz.".into());
    assert_eq!(hepsini_yaz(&mut y), Adim::Bekle);
    assert_eq!(k.sabitlendi.get(), 0);
    assert!(y.rapor(&Son::Bitti).contains("Buraya yaz."));
    k.yer.set(None);
    assert_eq!(hepsini_yaz(&mut y), Adim::Bos);
    assert_eq!(*k.metin.borrow(), "Bir. Buraya yaz.");
    y.al(vec![Oge::Sil]);
    hepsini_yaz(&mut y);
    y.al(vec![Oge::Sil]);
    hepsini_yaz(&mut y);
    assert_eq!(*k.metin.borrow(), "", "silme gecmisi korunur");
    // Mesguliyet bitince kullanici baska yerdeyse komuttur.
    k.yer.set(Some(Yer::Mesgul));
    y.buraya("Buraya yaz.".into());
    hepsini_yaz(&mut y);
    k.yer.set(Some(Yer::Baska));
    assert_eq!(hepsini_yaz(&mut y), Adim::Bos);
    assert_eq!((k.sabitlendi.get(), k.metin.borrow().as_str()), (1, ""));
}

#[test]
fn surerken_banka_sayfasina_gecilince_yazilmaz() {
    let k = kur("chrome.exe", "Form", alan("field", "Açıklama", 200));
    let adres = |a: &str| k.fake.with(|w| w.doc_url = Some((1, a.into())));
    adres("https://ornek.com/form");
    let p = k.pencere().unwrap();
    assert_eq!(p.yaz("Bir."), Yazim::Tamam);
    // Baslik bankayi ele vermiyor, alan da ayni gorunuyor.
    adres("https://www.akbank.com/giris");
    k.fake.with(|w| w.windows[0].title = "Hesabım".into());
    assert_eq!((p.yer(), p.yaz(" İki.")), (Yer::Baska, Yazim::Sonra));
    assert!(p.yeniden_sabitle().is_err());
    k.fake.with(|w| w.doc_url = None);
    assert_eq!(p.yer(), Yer::Baska, "adres okunamiyorsa yazilmaz");
    adres("https://ornek.com/form");
    k.fake.with(|w| w.windows[0].title = "Form 2".into());
    assert_eq!((p.yer(), p.yaz(" İki.")), (Yer::Burada, Yazim::Tamam));
}

#[test]
fn mesajlasmada_tek_satirlik_alana_satir_basilmaz() {
    let t = |exe: &str, baslik: &str, rol: &str, ad: &str, h| satir_tusu(&window(1, exe, baslik), &alan(rol, ad, h));
    for (exe, baslik, ad, h) in [
        ("outlook.exe", "Adsız - İleti", "Konu", 24),
        ("outlook.exe", "Adsız - İleti", "Kime", 90),
        ("chrome.exe", "Gelen Kutusu - Gmail", "Konu", 80),
        ("whatsapp.exe", "WhatsApp", "Grup adı", 30),
        ("telegram.exe", "Telegram", "Group name", 30),
        ("slack.exe", "Slack", "", 30),
    ] {
        assert_eq!(t(exe, baslik, "field", ad, h), None, "{ad}");
    }
    for (exe, baslik, rol, ad, h) in [
        ("outlook.exe", "Adsız - İleti", "document", "İleti gövdesi", 300),
        ("chrome.exe", "Gelen Kutusu - Gmail", "field", "İleti Gövdesi", 300),
        ("slack.exe", "Slack", "field", "#genel kanalına mesaj gönder", 24),
        ("claude.exe", "Claude", "field", "Write your prompt to Claude", 24),
        ("telegram.exe", "Telegram", "field", "Bir ileti yazın", 24),
    ] {
        assert_eq!(t(exe, baslik, rol, ad, h), Some("shift+enter"), "{ad}");
    }
}

#[test]
fn belirsiz_yazma_ikilenmez() {
    let k = kur("notepad.exe", "Not", alan("document", "Metin", 600));
    let p = k.pencere().unwrap();
    let sonuc = |m: &str| p.sonuc(Err(Hata { once: false, e: Error::Stale(m.into()) }), Some(String::new()));
    assert_eq!(sonuc("yazarken pencere degisti (0 karakter yazildi)"), Yazim::Sonra);
    assert_eq!(sonuc("yazarken pencere degisti (2 karakter yazildi)"), Yazim::Kismen(2));
    assert_eq!(sonuc("bilinmeyen neden"), Yazim::Sonra, "deger ayni: yazilmadi");
    k.fake.with(|w| w.focused.as_mut().unwrap().value = Some("Mer".into()));
    assert_eq!(sonuc("bilinmeyen neden"), Yazim::Belirsiz);
    // Odak baska alandaysa onun degeri olcu degildir.
    k.fake.with(|w| w.focused.as_mut().unwrap().runtime_id = vec![99]);
    assert_eq!(sonuc("odak baska bir ogede"), Yazim::Sonra);
}

struct Hayir;
impl ortak::Confirm for Hayir {
    fn ask(&self, _: &ortak::ConfirmRequest, _: &StopToken, _: Duration) -> bool {
        false
    }
}

/// Gercek Not Defteri, gercek klavye; yalniz ses sahtedir. Acilan sekmeyi deneyen kapatir.
#[cfg(windows)]
#[test]
#[ignore = "kullanicinin klavyesini kullanir"]
fn gercek_not_defterine_yazar() {
    let ad = format!("ajan-dikte-{}", std::process::id());
    let yol = std::env::temp_dir().join(format!("{ad}.txt"));
    std::fs::write(&yol, "").unwrap();
    let (u, d) = (Arc::new(ogeler::UiaElements::new()), Arc::new(ogeler::WinDesktop::new()));
    let stop = StopToken::new();
    let nobet = Arc::new(giris::Guard::start(stop.clone()).unwrap());
    let e = Engine::new(
        motor::Parts {
            screen: Arc::new(giris::GdiScreen),
            input: Arc::new(giris::SendInputDevice::new(Default::default())),
            elements: u.clone(),
            desktop: d.clone(),
            confirm: Arc::new(Hayir),
            risk: Arc::new(|a: &Action, c: &ortak::RiskContext| guvenlik::assess(a, c)),
            stop: stop.clone(),
            active: Arc::new(move |acik| nobet.set_active(acik)),
        },
        config(Mode::Drive),
    )
    .with_siradan(Arc::new(guvenlik::siradan));
    std::process::Command::new("notepad.exe").arg(&yol).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().unwrap();
    let bul = || d.windows().unwrap().into_iter().find(|w| w.title.contains(&ad));
    let bas = Instant::now();
    let w = loop {
        if let Some(w) = bul() {
            break w;
        }
        assert!(bas.elapsed() < Duration::from_secs(15), "Not Defteri acilmadi");
        std::thread::sleep(Duration::from_millis(100));
    };
    d.focus(&w).unwrap();
    std::thread::sleep(Duration::from_millis(1500));
    let bas = Instant::now();
    let son = calistir(
        &e,
        &stop,
        &Kulak {
            dinle: &|_, d| Ok(Some(konus(&[&[1, 2], &[10], &[3], &[8], &[1], &[6]], d))),
            cevir: &sahte_cevir,
            bitir: &|| false,
            dur: &|| false,
            goster: &|_, _| {},
        },
        (u.clone(), d.clone()),
        &|p| p.contains(&ad) || p.contains("Not") || p.contains("Notepad"),
        &|s| eprintln!("{s}"),
    );
    eprintln!("{son:?} {} ms", bas.elapsed().as_millis());
    let deger = u.focused().unwrap().and_then(|e| e.value).unwrap_or_default().replace("\r\n", "\n").replace('\r', "\n");
    let _ = std::fs::remove_file(&yol);
    assert_eq!(son.as_deref(), Ok("Dikte bitti."));
    assert_eq!(deger, "Bir. İki.\nBir.");
}
