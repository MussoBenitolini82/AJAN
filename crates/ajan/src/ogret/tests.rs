//! Sahte masaustuyle: gercek fare, klavye ya da kullanici dosyasi yok.
use super::depo::{Adim, Kayitli, Neden, Oge, Pencere};
use super::kayit::{dongu, Isleyici};
use super::*;
use giris::{Basili, HamOlay, HamTur, HamTus, KayitDurumu};
use ortak::*;
use std::time::{Duration, Instant};

#[path = "../../../motor/tests/ortam/mod.rs"]
mod ortam;
use ortam::{element, kit, window, Fake, Kit, World};

const YOK: Basili = Basili { shift: false, ctrl: false, alt: false, win: false, altgr: false, buyuk_kilit: false };
const CTRL: Basili = Basili { ctrl: true, ..YOK };
const TAB: u16 = 9;
const ENTER: u16 = 13;
const GERI: u16 = 8;

fn duzen() -> isize {
    #[cfg(windows)]
    return unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetKeyboardLayout(0) }.0 as isize;
    #[cfg(not(windows))]
    0
}

fn cevre(f: &Fake) -> Cevre {
    Cevre {
        elements: Arc::new(f.clone()),
        desktop: Arc::new(f.clone()),
        sinif: Arc::new(|h| if h == 77 { "Shell_TrayWnd".into() } else { "X".into() }),
        kisayollar: vec!["ctrl+alt+space".into()],
    }
}

struct Kayitta {
    fake: Fake,
    i: Isleyici,
    no: u64,
}
impl Kayitta {
    fn yeni() -> Self {
        let fake = Fake(Arc::new(Mutex::new(World::new())));
        let i = Isleyici::yeni(cevre(&fake));
        Kayitta { fake, i, no: 0 }
    }
    fn olay(&mut self, pencere: isize, tur: HamTur) {
        self.olay_an(Instant::now(), pencere, tur);
    }
    fn olay_an(&mut self, an: Instant, pencere: isize, tur: HamTur) {
        let on = self.fake.with(|w| w.front.unwrap());
        let o = HamOlay { an, odak_no: self.no, pencere, on, tur };
        self.no += u64::from(o.odak_tasir());
        self.i.isle(o);
    }
    fn tus(&mut self, vk: u16, basili: Basili) {
        let on = self.fake.with(|w| w.front.unwrap());
        self.olay(on, HamTur::Tus(HamTus { vk, tarama: 0, basili, duzen: duzen() }));
    }
    fn bak(&mut self) {
        let n = self.no;
        self.i.odak_bak(&|| n);
    }
    /// Her tustan sonra sorgu: gercek dongu de bos kuyrukta boyle yapar.
    fn yaz(&mut self, s: &str) {
        for c in s.chars() {
            self.tus(c.to_ascii_uppercase() as u16, YOK);
            self.bak();
        }
    }
    fn tik(&mut self, h: isize, x: i32, y: i32) {
        self.bas(h, x, y, YOK);
        self.olay(h, HamTur::Birak { dugme: Button::Left, x, y });
    }
    fn bas(&mut self, h: isize, x: i32, y: i32, basili: Basili) {
        self.olay(h, HamTur::Bas { dugme: Button::Left, x, y, basili });
    }
    fn odakla(&self, e: Element) {
        self.fake.with(|w| w.focused = Some(e));
    }
    fn bitir(self) -> Is {
        let k = self.i.bitir(Bitis::Kullanici);
        Is { ad: "t".into(), pencereler: k.pencereler, adimlar: k.adimlar }
    }
}
fn bekle(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}
fn parola() -> Element {
    Element { password: true, ..element(9, "field", "Kod", 170, &[]) }
}
fn alan(no: u32, ad: &str) -> Element {
    element(no, "field", ad, 130, &[])
}
/// Pencere adimlari disinda kalanlar.
fn oz(is: &Is) -> Vec<String> {
    is.adimlar.iter().filter(|k| k.adim != Adim::Pencere).map(|k| is.anlat(k)).collect()
}

// --- kayit ---

#[cfg(windows)]
#[test]
fn yazi_tek_adimda_toplanir_silinen_harf_gider() {
    let mut k = Kayitta::yeni();
    k.bak();
    k.yaz("abd");
    k.tus(GERI, YOK);
    k.bak();
    k.yaz("c");
    k.tus(ENTER, YOK);
    let is = k.bitir();
    assert_eq!(oz(&is), ["yaz: “abc”", "tuş: enter"]);
    assert_eq!(is.pencereler, [Pencere { exe: "notepad.exe".into(), baslik: "Not".into() }]);
    assert_eq!(is.adimlar[0].adim, Adim::Pencere);
    assert!(matches!(&is.adimlar[1].adim, Adim::Yaz { odak, .. } if odak.ad == "Ad" && odak.rol == "field"));
}

#[cfg(windows)]
#[test]
fn parola_alaninda_hicbir_tus_saklanmaz() {
    let mut k = Kayitta::yeni();
    k.odakla(parola());
    k.bak();
    k.yaz("gizem");
    k.tus(GERI, YOK);
    k.bak();
    k.tus(ENTER, YOK);
    let is = k.bitir();
    assert!(matches!(&is.adimlar[1].adim, Adim::Parola { alan, site: None, .. } if alan.rol == "field" && alan.ad == "Kod"), "{is:?}");
    assert!(matches!(&is.adimlar[2].adim, Adim::Tus { kombo, .. } if kombo == "enter"), "{is:?}");
    assert!(!serde_json::to_string(&is).unwrap().contains("gizem"));
    assert_eq!(is.adimlar.len(), 3, "{is:?}");
}

#[cfg(windows)]
#[test]
fn odak_tus_ile_sorgu_arasinda_parolaya_gecerse_saklanmaz() {
    let mut k = Kayitta::yeni();
    k.bak();
    k.yaz("ab");
    // Program odagi kendisi parola alanina tasidi; onceki sorgu hala "Ad" diyordu.
    k.odakla(parola());
    k.tus(b'S' as u16, YOK);
    k.tus(b'T' as u16, YOK);
    k.bak();
    k.yaz("uv");
    let is = k.bitir();
    assert!(matches!(&is.adimlar.last().unwrap().adim, Adim::Parola { site: None, .. }), "{is:?}");
    assert!(!is.adimlar.iter().any(|a| matches!(a.adim, Adim::Yaz { .. })), "{is:?}");
}

#[cfg(windows)]
#[test]
fn onceden_ya_da_sonradan_kaniti_olmayan_tus_saklanmaz() {
    // Hic sorgu yokken gelen tus.
    let mut k = Kayitta::yeni();
    k.yaz("a");
    k.yaz("b");
    let is = k.bitir();
    assert_eq!(is.adimlar.last().unwrap().adim, Adim::Elle { neden: Neden::Belirsiz });
    assert_eq!(is.adimlar.len(), 2, "ayni alanin devami da saklanmaz: {is:?}");

    // Son sorgudan sonra gelip hemen Tab'a giden tus.
    let mut k = Kayitta::yeni();
    k.bak();
    k.yaz("a");
    k.tus(b'B' as u16, YOK);
    k.tus(TAB, YOK);
    let is = k.bitir();
    let v = oz(&is);
    assert!(v.len() == 2 && v[0].starts_with("yazı: ") && v[1].starts_with("tuş: Tab;"), "{is:?}");
}

#[cfg(windows)]
#[test]
fn tab_sonrasi_geciken_odak_kanit_sayilmaz() {
    let mut k = Kayitta::yeni();
    k.bak();
    k.yaz("a");
    k.tus(TAB, YOK);
    bekle(40);
    // Uygulama gecikti: sorgu hala eski alani gosteriyor, oysa tuslar parolaya gidecek.
    k.bak();
    k.tus(b'S' as u16, YOK);
    k.bak();
    k.odakla(parola());
    k.bak();
    let is = k.bitir();
    assert_eq!(oz(&is)[..2], ["yaz: “a”", "tuş: tab"]);
    assert!(matches!(&is.adimlar.last().unwrap().adim, Adim::Parola { site: None, .. }), "{is:?}");

    // Odak gercekten yeni alana gectiyse saklanir.
    let mut k = Kayitta::yeni();
    k.bak();
    k.tus(TAB, YOK);
    k.odakla(alan(4, "Soyad"));
    bekle(40);
    k.bak();
    k.yaz("b");
    assert_eq!(oz(&k.bitir()), ["tuş: tab", "yaz: “b”"]);
}

#[test]
fn sorgu_sirasinda_gelen_tik_kaniti_gecersiz_kilar() {
    let mut k = Kayitta::yeni();
    k.bak();
    k.tus(0x27, YOK);
    let n = std::cell::Cell::new(0);
    // Kancanin sayaci sorgu bitmeden artti.
    k.i.odak_bak(&|| n.replace(n.get() + 1));
    assert_eq!(oz(&k.bitir()), ["tuş: Right; nereye gittiği kesinleşmedi, kullanıcı kendi basacak"]);
}

#[test]
fn kesinlesmeyen_kisayol_adiyla_soylenir_parolada_soylenmez() {
    let mut k = Kayitta::yeni();
    k.tus(TAB, YOK);
    k.tus(TAB, YOK);
    k.tus(b'S' as u16, CTRL);
    let is = k.bitir();
    assert_eq!(oz(&is), ["tuş: Tab (2 kez), Ctrl+S; nereye gittiği kesinleşmedi, kullanıcı kendi basacak"]);

    let mut k = Kayitta::yeni();
    k.odakla(parola());
    k.bak();
    k.tus(0x27, YOK);
    k.tus(ENTER, YOK);
    let is = k.bitir();
    assert!(matches!(&is.adimlar[1].adim, Adim::Parola { site: None, .. }), "{is:?}");
    assert!(matches!(&is.adimlar[2].adim, Adim::Tus { kombo, .. } if kombo == "enter"), "{is:?}");
    assert_eq!(oz(&is).len(), 2, "{is:?}");
}

#[cfg(windows)]
#[test]
fn parola_alanindan_gecmek_parola_adimi_degil() {
    for (vk, basili, ad) in [(TAB, Basili { shift: true, ..YOK }, "Shift+Tab"), (0x1B, YOK, "Esc")] {
        let mut k = Kayitta::yeni();
        k.odakla(parola());
        k.bak();
        k.tus(vk, basili);
        let v = oz(&k.bitir());
        assert!(v.len() == 1 && v[0].starts_with(&format!("tuş: {ad}")), "{v:?}");
    }
    // Yapistirilan parola yine parola adimidir.
    let mut k = Kayitta::yeni();
    k.odakla(parola());
    k.bak();
    k.tus(b'V' as u16, CTRL);
    assert!(matches!(&k.bitir().adimlar.last().unwrap().adim, Adim::Parola { .. }));
}

#[cfg(windows)]
#[test]
fn kesinlesmeyen_bosluktan_sonra_yazilan_saklanir() {
    let mut k = Kayitta::yeni();
    k.odakla(element(2, "button", "Tamam", 60, &[]));
    k.bak();
    k.tus(0x27, YOK);
    k.tus(0x20, YOK);
    bekle(40);
    k.odakla(alan(4, "Soyad"));
    k.bak();
    k.yaz("ab");
    assert_eq!(oz(&k.bitir()).last().map(String::as_str), Some("yaz: “ab”"));
}

#[cfg(windows)]
#[test]
fn one_gecen_pencerenin_parolasi_oncekine_yazilmaz() {
    let mut k = Kayitta::yeni();
    k.bak();
    k.tus(b'A' as u16, YOK);
    k.fake.with(|w| w.front = Some(2));
    k.odakla(Element { hwnd: 2, ..parola() });
    k.bak();
    let is = k.bitir();
    assert!(!is.adimlar.iter().any(|a| matches!(a.adim, Adim::Parola { .. })), "{is:?}");
}

#[cfg(windows)]
#[test]
fn banka_sitesinde_ve_kod_alaninda_yazi_saklanmaz() {
    let dene = |url: &str, ad: &str| {
        let mut k = Kayitta::yeni();
        k.fake.with(|w| {
            w.windows[0].exe = "chrome.exe".into();
            w.windows[0].title = "Bireysel Giriş".into();
            w.doc_url = Some((1, url.into()));
        });
        k.odakla(alan(4, ad));
        k.bak();
        k.yaz("123456");
        k.bitir().adimlar.last().unwrap().adim.clone()
    };
    assert_eq!(dene("https://online.ziraat.com.tr/giris", "Müşteri Numarası"), Adim::Elle { neden: Neden::Parola });
    assert_eq!(dene("https://example.com/giris", "Doğrulama Kodu"), Adim::Elle { neden: Neden::Parola });
    assert!(matches!(dene("https://example.com/giris", "Müşteri Numarası"), Adim::Yaz { .. }));
}

#[test]
fn gec_islenen_tikta_oge_yazilmaz() {
    let mut k = Kayitta::yeni();
    let eski = Instant::now().checked_sub(Duration::from_millis(600)).unwrap();
    k.olay_an(eski, 1, HamTur::Bas { dugme: Button::Left, x: 20, y: 15, basili: YOK });
    k.olay_an(eski, 1, HamTur::Birak { dugme: Button::Left, x: 20, y: 15 });
    let is = k.bitir();
    assert_eq!(oz(&is).len(), 1);
    assert!(matches!(&is.adimlar.last().unwrap().adim, Adim::Elle { neden: Neden::Diger(_) }), "{is:?}");
}

#[cfg(windows)]
#[test]
fn parolaya_benzeyen_metin_ve_gizli_pencere_saklanmaz() {
    use windows::Win32::UI::Input::KeyboardAndMouse::{VkKeyScanExW, HKL};
    let mut k = Kayitta::yeni();
    k.bak();
    for c in "akia123456".encode_utf16() {
        // Turkce Q'da "i" icin Windows AltGr+I der.
        let t = unsafe { VkKeyScanExW(c, HKL(duzen() as *mut _)) } as u16;
        let altgr = t >> 8 == 6;
        k.tus(t & 0xff, Basili { ctrl: altgr, alt: altgr, altgr, ..YOK });
        k.bak();
    }
    let is = k.bitir();
    assert_eq!((is.adimlar.len(), &is.adimlar[1].adim), (2, &Adim::Elle { neden: Neden::Parola }));

    // Terminalde sorulan parola parola alani gibi gorunmez.
    let mut k = Kayitta::yeni();
    k.fake.with(|w| w.windows[0].exe = "windowsterminal.exe".into());
    k.bak();
    k.yaz("abc");
    k.tus(ENTER, YOK);
    let is = k.bitir();
    assert_eq!((is.adimlar.len(), &is.adimlar[1].adim), (2, &Adim::Elle { neden: Neden::Parola }));
}

#[test]
fn tuslar_ve_kisayollar() {
    let mut k = Kayitta::yeni();
    k.bak();
    for _ in 0..3 {
        k.tus(0x27, YOK);
        k.bak();
    }
    k.tus(b'S' as u16, CTRL);
    bekle(40);
    k.bak();
    // Ajan'in kendi kisayolu ve pencere degistirme isin parcasi degil.
    k.tus(0x20, Basili { ctrl: true, alt: true, ..YOK });
    k.tus(TAB, Basili { alt: true, ..YOK });
    assert_eq!(oz(&k.bitir()), ["tuş: right (3 kez)", "tuş: ctrl+s"]);
}

#[test]
fn tik_ogesi_cift_tik_ve_pencere_degisimi() {
    let mut k = Kayitta::yeni();
    k.bak();
    k.tik(1, 20, 15);
    k.tik(1, 21, 15);
    k.fake.with(|w| {
        w.windows.remove(0);
        w.front = Some(2);
        w.elements.push(Element { hwnd: 2, ..element(7, "link", "Rapor", 300, &[]) });
    });
    k.tik(2, 20, 305);
    let is = k.bitir();
    let hepsi: Vec<String> = is.adimlar.iter().map(|a| is.anlat(a)).collect();
    assert_eq!(hepsi, [
        "notepad penceresine geç (“Not”)",
        "“Kaydet” düğmesi: çift tıkla",
        "gizli penceresine geç (“Banka”)",
        "“Rapor” bağlantısı: tıkla",
    ]);
    assert!(matches!(is.adimlar[1].adim, Adim::Tikla { x: 20, y: 15, en: 1000, boy: 800, .. }));
}

#[test]
fn surukleme_ve_degistiricili_tik_kullaniciya_kalir() {
    let mut k = Kayitta::yeni();
    k.bas(1, 20, 55, YOK);
    k.olay(1, HamTur::Birak { dugme: Button::Left, x: 200, y: 55 });
    k.bas(1, 20, 15, CTRL);
    assert_eq!(oz(&k.bitir()), ["sürükleme: kullanıcı kendi yapacak", "Ctrl/Shift/Alt ile tıklama: kullanıcı kendi yapacak"]);

    // Pencereyi tasimak adim degildir.
    let mut k = Kayitta::yeni();
    k.bas(1, 20, 15, YOK);
    k.fake.with(|w| w.windows[0].rect.x = 180);
    k.olay(1, HamTur::Birak { dugme: Button::Left, x: 200, y: 15 });
    assert!(oz(&k.bitir()).is_empty());
}

#[test]
fn gorev_cubugu_alinmaz_acilan_pencere_alinir() {
    let mut k = Kayitta::yeni();
    k.bak();
    k.tik(77, 5, 5);
    k.fake.with(|w| w.front = Some(2));
    bekle(40);
    k.bak();
    let is = k.i.bitir(Bitis::Kullanici);
    assert_eq!(is.atlanan, 1);
    assert_eq!(is.adimlar, [Kayitli { p: Some(0), adim: Adim::Pencere }]);
    assert_eq!(is.pencereler[0].exe, "gizli.exe");
}

#[test]
fn kaydirma_toplanir() {
    let mut k = Kayitta::yeni();
    for d in [120, 120, 40, 80, -120] {
        k.olay(1, HamTur::Teker { yatay: 0, dikey: d, x: 30, y: 40 });
    }
    assert_eq!(oz(&k.bitir()), ["aşağı kaydır (3)", "yukarı kaydır (1)"]);
}

#[test]
fn dongu_sinirda_ve_istenince_biter() {
    let fake = Fake(Arc::new(Mutex::new(World::new())));
    let (tx, rx) = std::sync::mpsc::sync_channel(1000);
    // Yuklu bilgisayarda bayat sayilmasin diye an ileride.
    let olay = |x| HamOlay {
        an: Instant::now() + Duration::from_secs(5),
        odak_no: 0,
        pencere: 1,
        on: 1,
        tur: HamTur::Bas { dugme: Button::Left, x, y: 15, basili: YOK },
    };
    let (durum, dur) = (KayitDurumu::default(), AtomicBool::new(false));
    for i in 0..500 {
        tx.send(olay(20 + (i % 2) * 40)).unwrap();
    }
    let k = dongu(cevre(&fake), &rx, &durum, &dur, Duration::from_secs(60));
    assert!(k.son == Bitis::Adim && k.adimlar.len() <= 200 && k.adimlar.len() > 190);
    while rx.try_recv().is_ok() {}
    assert!(dongu(cevre(&fake), &rx, &durum, &dur, Duration::from_millis(50)).son == Bitis::Sure);
    dur.store(true, Ordering::SeqCst);
    tx.send(olay(20)).unwrap();
    let k = dongu(cevre(&fake), &rx, &durum, &dur, Duration::from_secs(60));
    assert!(k.son == Bitis::Kullanici && k.adimlar.len() == 2);
    drop(tx);
    dur.store(false, Ordering::SeqCst);
    assert!(dongu(cevre(&fake), &rx, &durum, &dur, Duration::from_secs(60)).son == Bitis::Kayip);
    // Kancanin suresi alicidan biraz once doldu.
    assert!(dongu(cevre(&fake), &rx, &durum, &dur, Duration::from_secs(3)).son == Bitis::Sure);
    durum.kayip_say();
    assert!(dongu(cevre(&fake), &rx, &durum, &dur, Duration::from_secs(3)).son == Bitis::Kayip);
}

#[test]
fn kendiliginden_biten_kayit_yenisini_engellemez_gecerliyse_silinmez() {
    let s = Sahne::yeni("biten", Mode::Drive);
    let bitmis = |son, adimlar| {
        let k = Kayit { son, ..kayit(adimlar) };
        *kilit(&s.o.0.durum) =
            Durum::Suruyor { dur: Arc::default(), bitti: Arc::new(AtomicBool::new(true)), is: std::thread::spawn(move || k) };
    };
    // Kanca kurulmasin diye `basla` yerine ilk adimi sinanir.
    for (son, a) in [(Bitis::Kayip, vec![yaz("x")]), (Bitis::Sure, vec![])] {
        bitmis(son, a);
        s.o.biteni_al();
        assert!(matches!(*kilit(&s.o.0.durum), Durum::Bos));
    }
    bitmis(Bitis::Sure, vec![yaz("kalan")]);
    for _ in 0..2 {
        assert!(s.o.basla(Arc::new(|_: &str| {})).unwrap_err().contains("adı bekleniyor"));
    }
    assert!(s.o.bitir(Some("uzun")).unwrap().contains("kalan"));
}

// --- saklama ---

struct Sahne {
    k: Kit,
    o: Ogret,
    yol: PathBuf,
}
impl Sahne {
    fn yeni(ad: &str, mode: Mode) -> Self {
        let k = kit(mode);
        let d = std::env::temp_dir().join(format!("ajan-ogret-{ad}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let yol = d.join("ogretilenler.json");
        let s = Duration::from_millis(400);
        let sure = Sureler { oge: s, odak: s, pencere: s, acilis: s };
        Sahne { o: Ogret::kur(cevre(&k.fake), Some(yol.clone()), sure), k, yol }
    }
    fn ogret(&self, adimlar: Vec<Adim>) {
        let mut a = vec![Kayitli { p: Some(0), adim: Adim::Pencere }];
        a.extend(adimlar.into_iter().map(|adim| Kayitli { p: Some(0), adim }));
        let p = Pencere { exe: "notepad.exe".into(), baslik: "Not".into() };
        let is = Is { ad: "Fatura".into(), pencereler: vec![p], adimlar: a };
        assert!(depo::kaydet(&self.yol, &is, true).unwrap());
    }
    fn oynat(&self) -> std::result::Result<String, String> {
        self.o.oynat(&self.k.engine, &self.k.stop, "fatura", &|_| {})
    }
    fn giden(&self) -> Vec<String> {
        self.k.fake.sent()
    }
}
impl Drop for Sahne {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(self.yol.parent().unwrap());
    }
}
fn tikla(rol: &str, ad: &str, y: i32) -> Adim {
    Adim::Tikla { oge: Oge { rol: rol.into(), ad: ad.into() }, dugme: Button::Left, adet: 1, x: 20, y, en: 1000, boy: 800 }
}
fn yaz(metin: &str) -> Adim {
    Adim::Yaz { metin: metin.into(), odak: Oge { rol: "field".into(), ad: "Ad".into() } }
}
fn tus(kombo: &str) -> Adim {
    Adim::Tus { kombo: kombo.into(), adet: 1, odak: Oge { rol: "field".into(), ad: "Ad".into() } }
}
fn kayit(adimlar: Vec<Adim>) -> Kayit {
    Kayit {
        pencereler: vec![Pencere { exe: "notepad.exe".into(), baslik: "Not".into() }],
        adimlar: adimlar.into_iter().map(|adim| Kayitli { p: Some(0), adim }).collect(),
        atlanan: 0,
        son: Bitis::Kullanici,
    }
}

#[test]
fn ayni_ad_haber_verir_ezmez() {
    let s = Sahne::yeni("ad", Mode::Drive);
    let ver = |a| *kilit(&s.o.0.durum) = Durum::Adsiz(kayit(a));
    assert!(s.o.bitir(Some("fatura")).is_err(), "kayit yokken");
    ver(vec![yaz("ilk")]);
    assert!(s.o.bitir(None).unwrap_err().contains("ad ver"));
    assert!(s.o.bitir(Some(" Fatura ")).unwrap().contains("yaz: “ilk”"));
    ver(vec![yaz("yeni"), Adim::Elle { neden: Neden::Parola }]);
    let e = s.o.bitir(Some("FATURA")).unwrap_err();
    assert!(e.contains("zaten var"), "{e}");
    assert!(depo::bul(&s.yol, "fatura").unwrap().ozet().contains("ilk"), "eski is durmali");
    assert!(e.contains("/ogret degistir FATURA"), "{e}");
    let ok = s.o.degistir("fatura").unwrap();
    assert!(ok.contains("1 adımda durup") && depo::bul(&s.yol, "fatura").unwrap().ozet().contains("yeni"));
    assert!(s.o.adlar() == ["fatura"] && s.o.listele().unwrap().contains("fatura (2 adım; notepad)"));
    assert!(s.o.sil("rapor").is_err());
    s.o.sil("Fatura").unwrap();
    assert!(s.o.adlar().is_empty());
}

#[test]
fn degistir_ile_biten_ad_eskisini_ezmez() {
    let s = Sahne::yeni("ezme", Mode::Drive);
    let ver = |a| *kilit(&s.o.0.durum) = Durum::Adsiz(kayit(a));
    let yap = |c: &str| s.o.komut(c, &s.k.engine, &s.k.stop, Arc::new(|_: &str| {}), &|_| {});
    ver(vec![yaz("ilk")]);
    s.o.bitir(Some("adres")).unwrap();
    ver(vec![yaz("yeni")]);
    let c = cumle("öğretme bitti adı adres değiştir").unwrap();
    yap(c.strip_prefix("/ogret ").unwrap()).unwrap();
    assert_eq!(s.o.adlar(), ["adres", "adres değiştir"]);
    assert!(depo::bul(&s.yol, "adres").unwrap().ozet().contains("ilk"));
    ver(vec![yaz("son")]);
    assert!(yap("bitir adres").unwrap_err().contains("zaten var"));
    yap("değiştir adres").unwrap();
    assert!(depo::bul(&s.yol, "adres").unwrap().ozet().contains("son"));
}

#[test]
fn eski_neden_bicimleri_okunur() {
    for (j, n) in [
        (r#""parola""#, Neden::Parola),
        (r#""belirsiz""#, Neden::Belirsiz),
        (r#"{"diger":"sürükleme"}"#, Neden::Diger("sürükleme".into())),
        (r#"{"tuslar":["ctrl+s"]}"#, Neden::Tuslar(vec!["ctrl+s".into()])),
    ] {
        assert_eq!(serde_json::from_str::<Neden>(j).unwrap(), n);
    }
}

#[test]
fn dosya_bicimi_gidip_gelir() {
    let s = Sahne::yeni("bicim", Mode::Drive);
    s.ogret(vec![
        tikla("button", "Kaydet", 15),
        yaz("şğı"),
        tus("ctrl+s"),
        Adim::Kaydir { dx: 0, dy: 3, x: 1, y: 2, en: 3, boy: 4 },
        Adim::Elle { neden: Neden::Diger("sürükleme".into()) },
    ]);
    let is = depo::bul(&s.yol, "fatura").unwrap();
    assert_eq!(is.adimlar.len(), 6);
    assert_eq!(serde_json::from_str::<Is>(&serde_json::to_string(&is).unwrap()).unwrap(), is);
}

// --- oynatma ---

#[test]
fn is_sirayla_tekrarlanir() {
    let s = Sahne::yeni("tekrar", Mode::Drive);
    s.k.fake.with(|w| w.front = Some(2));
    s.ogret(vec![tikla("button", "Kaydet", 700), yaz("merhaba"), tus("ctrl+s")]);
    assert!(s.oynat().unwrap().contains("bitti"));
    assert_eq!(s.giden(), ["one 1", "oge Kaydet Invoke -", "yaz merhaba", "tus ctrl+s"]);
}

#[test]
fn tus_adlari_okunur_yazilir() {
    let t = |v: &[&str]| depo::tuslari_yaz(&v.iter().map(|s| s.to_string()).collect::<Vec<_>>());
    assert_eq!(t(&["tab", "tab", "ctrl+s"]), "Tab (2 kez), Ctrl+S");
    assert_eq!(t(&["ctrl++", "+"]), "Ctrl++, +");
}

/// Kalabalik pencerede dugmenin ortasindaki yazi gorulur: dugme onun altinda sayilmaz.
#[test]
fn kalabalik_pencerede_dugmenin_yazisi_dugmedir() {
    let s = Sahne::yeni("kalabalik", Mode::Drive);
    s.k.fake.with(|w| {
        for i in 0..160 {
            w.elements.push(Element { rect: Rect { x: 700, y: i, w: 5, h: 1 }, ..element(1000 + i as u32, "text", "satır", 0, &[]) });
        }
        let dugme = element(9001, "button", "Onayla", 500, &[]);
        w.elements.push(Element { role: "text".into(), runtime_id: vec![9, 9], ..dugme.clone() });
        w.elements.push(dugme);
    });
    s.ogret(vec![tikla("button", "Onayla", 505)]);
    s.oynat().unwrap();
    assert_eq!(s.giden().len(), 1, "{:?}", s.giden());
    // Ustunde baska adli bir sey varsa yine tiklanmaz.
    s.k.fake.with(|w| w.elements.iter_mut().filter(|e| e.role == "text" && e.name == "Onayla").for_each(|e| e.name = "Sil".into()));
    assert!(s.oynat().unwrap_err().contains("altında"));
    assert_eq!(s.giden().len(), 1);
}

#[test]
fn bulunamayan_ya_da_belirsiz_ogede_durur() {
    let s = Sahne::yeni("yok", Mode::Drive);
    // Konumda baska bir dugme var: kor tiklanmaz.
    s.ogret(vec![tikla("button", "Gönder", 15), yaz("x")]);
    let e = s.oynat().unwrap_err();
    assert!(e.contains("2. adımda") && e.contains("Gönder") && e.contains("bulunamadı"), "{e}");
    s.k.fake.with(|w| w.elements.push(element(8, "button", "Kaydet", 200, &[ElementAct::Invoke])));
    s.ogret(vec![tikla("button", "Kaydet", 15), yaz("x")]);
    let e = s.oynat().unwrap_err();
    assert!(e.contains("birden çok"), "{e}");
    assert!(s.giden().is_empty(), "{:?}", s.giden());
    // Kullanici duzeltince ayni adimdan surer.
    s.k.fake.with(|w| w.elements.pop());
    s.o.devam(&s.k.engine, &s.k.stop, &|_| {}).unwrap();
    assert_eq!(s.giden(), ["oge Kaydet Invoke -", "yaz x"]);
    assert!(s.o.devam(&s.k.engine, &s.k.stop, &|_| {}).is_err());
}

#[test]
fn konum_yalniz_adsiz_ogede_ve_ayni_boyda() {
    let s = Sahne::yeni("konum", Mode::Drive);
    s.k.fake.with(|w| w.elements.push(element(8, "slider", "", 200, &[])));
    s.ogret(vec![tikla("slider", "", 205)]);
    s.oynat().unwrap();
    assert_eq!(s.giden(), ["tik 20,205 Left 1"]);
    // Orada baska turden bir sey varsa ya da boyut degistiyse tiklanmaz.
    s.ogret(vec![tikla("slider", "", 15)]);
    assert!(s.oynat().is_err());
    s.ogret(vec![tikla("slider", "", 205)]);
    s.k.fake.with(|w| w.windows[0].rect.w = 900);
    assert!(s.oynat().unwrap_err().contains("boyutu"));
    assert_eq!(s.giden().len(), 1);
}

#[test]
fn acilir_menu_ogesi_adiyla_dogrulanir() {
    let s = Sahne::yeni("menu", Mode::Drive);
    let menu = |ad: &str| {
        let mut w = window(5, "notepad.exe", "");
        w.pid = 4_000_000_001;
        w.rect = Rect { x: 0, y: 400, w: 200, h: 100 };
        (w, Element { hwnd: 5, ..element(1, "menuitem", ad, 410, &[]) })
    };
    s.k.fake.with(|w| (w.over, w.owned) = (Some(menu("Yazdır")), Some(5)));
    s.ogret(vec![tikla("menuitem", "Yazdır", 415)]);
    s.oynat().unwrap();
    assert_eq!(s.giden(), ["tik 60,420 Left 1"]);
    s.k.fake.with(|w| w.over = Some(menu("Tümünü sil")));
    assert!(s.oynat().is_err());
    assert_eq!(s.giden().len(), 1);
    // Pencereden tasan menuye motor tiklamaz: is kesilmez, kullaniciya birakilir.
    s.k.fake.with(|w| {
        let mut m = menu("Yazdır");
        m.1.rect.x = 2_000;
        w.over = Some(m);
    });
    assert!(s.oynat().unwrap().contains("kendin tıkla"));
    assert_eq!(s.giden().len(), 1);
}

#[test]
fn parola_adiminda_durur_sonra_surer() {
    let s = Sahne::yeni("parola", Mode::Drive);
    s.ogret(vec![yaz("ali"), Adim::Elle { neden: Neden::Parola }, tikla("button", "Kaydet", 15)]);
    let m = s.oynat().unwrap();
    assert!(m.contains("3. adımda") && m.contains("parola") && m.contains("devam"), "{m}");
    assert_eq!(s.giden(), ["yaz ali"]);
    s.o.devam(&s.k.engine, &s.k.stop, &|_| {}).unwrap();
    assert_eq!(s.giden(), ["yaz ali", "oge Kaydet Invoke -"]);
}

#[test]
fn yanlis_odakta_ve_parolada_yazmaz() {
    let s = Sahne::yeni("odak", Mode::Drive);
    s.ogret(vec![yaz("ali"), tus("enter")]);
    s.k.fake.with(|w| w.focused = Some(alan(4, "Eski")));
    assert!(s.oynat().unwrap_err().contains("odakta değil"));
    s.k.fake.with(|w| w.focused = Some(Element { password: true, ..alan(3, "Ad") }));
    assert!(s.oynat().unwrap_err().contains("parola"));
    assert!(s.giden().is_empty());
}

#[test]
fn deneme_kipi_hicbir_seye_dokunmaz() {
    for mode in [Mode::DryRun, Mode::Guide] {
        let s = Sahne::yeni("deneme", mode);
        s.ogret(vec![tikla("button", "Kaydet", 15), yaz("x")]);
        let m = s.oynat().unwrap();
        assert!(m.contains("dokunmam") && m.contains("“Kaydet” düğmesi"), "{m}");
        assert!(s.giden().is_empty() && s.k.fake.with(|w| w.listed.is_empty() && w.captured.is_empty()));
    }
}

#[test]
fn onay_ve_engel_gecerli_kalir() {
    let s = Sahne::yeni("onay", Mode::Drive);
    s.k.fake.with(|w| {
        w.elements.push(element(8, "button", "Onayli", 200, &[ElementAct::Invoke]));
        w.elements.push(element(9, "button", "Sil", 240, &[ElementAct::Invoke]));
        w.approve = false;
    });
    s.ogret(vec![tikla("button", "Onayli", 205), yaz("x")]);
    assert!(s.oynat().unwrap_err().contains("onay verilmedi"));
    s.ogret(vec![tikla("button", "Sil", 245), yaz("x")]);
    assert!(s.oynat().unwrap_err().contains("engelledi"));
    assert!(s.giden().is_empty() && s.k.fake.with(|w| w.asked.len()) == 1);
}

#[test]
fn durdurma_kalan_adimlari_keser() {
    let s = Sahne::yeni("dur", Mode::Drive);
    let t = s.k.stop.clone();
    s.k.fake.with(|w| w.on_send = Some(Box::new(move |_| t.stop())));
    s.ogret(vec![yaz("bir"), tikla("button", "Kaydet", 15), yaz("iki")]);
    assert!(s.oynat().unwrap_err().contains("Esc"));
    assert_eq!(s.giden(), ["yaz bir"]);
    // Araya girip duzelen duraklama da isi bitirir.
    let s = Sahne::yeni("dur2", Mode::Drive);
    let t = s.k.stop.clone();
    s.k.fake.with(|w| {
        w.on_send = Some(Box::new(move |_| {
            t.pause();
            t.clear_pause();
        }))
    });
    s.ogret(vec![yaz("bir"), yaz("iki")]);
    assert!(s.oynat().is_err());
    assert_eq!(s.giden(), ["yaz bir"]);
}

#[test]
fn kapali_program_bir_kez_acilir() {
    let s = Sahne::yeni("ac", Mode::Drive);
    let w = s.k.fake.with(|w| w.windows.remove(0));
    s.ogret(vec![yaz("x")]);
    assert!(s.oynat().is_err(), "acilmadi");
    assert_eq!(s.giden(), ["ac notepad.exe"]);
    s.k.fake.with(|d| {
        d.on_send = Some(Box::new(move |d| {
            if d.windows.len() == 1 {
                d.windows.insert(0, w.clone());
            }
        }))
    });
    s.oynat().unwrap();
    assert_eq!(s.giden()[1..], ["ac notepad.exe", "yaz x"]);
}

#[test]
fn birden_cok_pencerede_tahmin_yok() {
    let s = Sahne::yeni("cok", Mode::Drive);
    s.k.fake.with(|w| {
        w.windows[0].title = "a".into();
        w.windows.push(window(3, "notepad.exe", "b"));
    });
    s.ogret(vec![yaz("x")]);
    assert!(s.oynat().unwrap_err().contains("2 tane notepad"));
    assert!(s.giden().is_empty());
    // Basligi tutan tek pencere secilir.
    s.k.fake.with(|w| w.windows[0].title = "Not".into());
    s.oynat().unwrap();
}

fn baslik(s: &Sahne, b: &str) {
    s.k.fake.with(|w| w.windows[0].title = b.into());
}

#[test]
fn baska_belgeye_yazmaz_onaylaninca_surer() {
    for ilk in [yaz("x"), tus("ctrl+s"), tus("enter"), tikla("slider", "", 205)] {
        let s = Sahne::yeni("belge", Mode::Drive);
        s.k.fake.with(|w| w.elements.push(element(8, "slider", "", 200, &[])));
        baslik(&s, "gunluk.txt");
        s.ogret(vec![ilk, tus("ctrl+s")]);
        let e = s.oynat().unwrap_err();
        assert!(e.contains("“Not”") && e.contains("“gunluk.txt”") && e.contains("devam"), "{e}");
        assert!(s.giden().is_empty(), "{:?}", s.giden());
        // Sorulduktan sonra baska belgeye gecildiyse onay o belge icin degildir.
        baslik(&s, "baska.txt");
        assert!(s.o.devam(&s.k.engine, &s.k.stop, &|_| {}).unwrap_err().contains("“baska.txt”"));
        assert!(s.giden().is_empty());
        s.o.devam(&s.k.engine, &s.k.stop, &|_| {}).unwrap();
        assert_eq!(s.giden().len(), 2, "bir onay butun ise yeter");
        // Onay sonraki calistirmaya kalmaz.
        assert!(s.oynat().is_err());
        assert_eq!(s.giden().len(), 2);
    }
}

#[test]
fn sorulunca_dogru_pencere_acilirsa_o_kullanilir() {
    let s = Sahne::yeni("dogru", Mode::Drive);
    baslik(&s, "gunluk.txt");
    s.ogret(vec![yaz("x")]);
    assert!(s.oynat().is_err());
    s.k.fake.with(|w| {
        w.windows.push(window(3, "notepad.exe", "Not"));
        w.front = Some(3);
        w.focused.as_mut().unwrap().hwnd = 3;
        w.elements.iter_mut().for_each(|e| e.hwnd = 3);
    });
    s.o.devam(&s.k.engine, &s.k.stop, &|_| {}).unwrap();
    assert_eq!(s.giden(), ["yaz x"]);
}

#[test]
fn baslik_is_icinde_degisirse_durmaz() {
    // Yildizli baslik ayni belgedir; sonraki degisimler de isin kendi sonucudur.
    let s = Sahne::yeni("yildiz", Mode::Drive);
    baslik(&s, "*Not");
    s.k.fake.with(|w| w.on_send = Some(Box::new(|w| w.windows[0].title = format!("sayfa {}", w.sent.len()))));
    s.ogret(vec![yaz("x"), tus("ctrl+s"), yaz("y")]);
    s.oynat().unwrap();
    assert_eq!(s.giden(), ["yaz x", "tus ctrl+s", "yaz y"]);
}

#[test]
fn isin_actigi_pencere_sorulmaz() {
    let s = Sahne::yeni("yeni", Mode::Drive);
    s.k.fake.with(|w| {
        w.on_send = Some(Box::new(|w| {
            if w.windows.len() == 2 {
                w.windows.push(window(3, "notepad.exe", "Adsız 7"));
                w.front = Some(3);
                w.focused.as_mut().unwrap().hwnd = 3;
            }
        }))
    });
    let p = |b: &str| Pencere { exe: "notepad.exe".into(), baslik: b.into() };
    let adim = |p, adim| Kayitli { p: Some(p), adim };
    // Araya giren elle adim, pencerenin is sirasinda acildigini unutturmaz.
    let adimlar = vec![adim(0, tikla("button", "Kaydet", 15)), adim(0, Adim::Elle { neden: Neden::Parola }), adim(1, yaz("x"))];
    let is = Is { ad: "Fatura".into(), pencereler: vec![p("Not"), p("Adsız 1")], adimlar };
    depo::kaydet(&s.yol, &is, true).unwrap();
    s.oynat().unwrap();
    s.o.devam(&s.k.engine, &s.k.stop, &|_| {}).unwrap();
    assert_eq!(s.giden(), ["oge Kaydet Invoke -", "yaz x"]);
}

#[test]
fn yarida_kalan_tus_tekrari_bastan_basilmaz() {
    let s = Sahne::yeni("tekrarli", Mode::Drive);
    s.k.fake.with(|w| {
        w.on_send = Some(Box::new(|w| {
            if w.sent.len() == motor::MAX_ACTIONS {
                w.windows.remove(0);
                w.front = Some(2);
            }
        }))
    });
    let Adim::Tus { kombo, odak, .. } = tus("down") else { unreachable!() };
    s.ogret(vec![Adim::Tus { kombo, adet: 50, odak }]);
    let e = s.oynat().unwrap_err();
    assert!(e.contains("Sonraki adımlara geçmedim"), "{e}");
    assert_eq!(s.giden().len(), motor::MAX_ACTIONS);
    assert!(s.o.devam(&s.k.engine, &s.k.stop, &|_| {}).unwrap_err().contains("Yarım kalan bir iş yok"));
}

// --- cumleler ---

#[test]
fn cumleler() {
    for (c, k) in [
        ("Sana bir iş öğreteceğim", "/ogret"),
        ("Ajan, beni izle öğren!", "/ogret"),
        ("öğretme bitti", "/ogret bitir"),
        ("Öğretme bitti, adı fatura", "/ogret bitir fatura"),
        ("öğretme bitti adı Haftalık Rapor olsun", "/ogret bitir Haftalık Rapor"),
        ("bunu fatura adıyla öğren", "/ogret bitir fatura"),
        ("öğrettiklerimi göster", "/ogret liste"),
        ("Sana neler öğrettim?", "/ogret liste"),
        ("öğretmekten vazgeçtim", "/ogret iptal"),
    ] {
        assert_eq!(cumle(c).as_deref(), Some(k), "{c}");
    }
    for c in [
        "bana ingilizce öğret",
        "sana bir iş vereceğim",
        "öğretmenim bitti dedi",
        "öğretme bitti adı ne olsun",
        "öğretme bitti adı ne?",
        "öğretme bitti mi?",
        "öğretme bitti?",
        "sana bir iş öğreteceğim?",
        "bunu öğren",
        "beni izle",
        "fatura işini yap",
        "/ogret",
        "",
        "sana bir iş öğreteceğim ama önce şu dosyayı aç",
    ] {
        assert_eq!(cumle(c), None, "{c}");
    }
}

#[test]
fn is_cumlesi_yalniz_var_olan_ad() {
    let adlar = ["Fatura".to_string(), "haftalık rapor".into()];
    for (c, k) in [
        ("fatura işini yap", Some("/ogret yap Fatura")),
        ("Haftalık rapor işini tekrarla", Some("/ogret yap haftalık rapor")),
        ("öğrettiğim fatura işini yapar mısın", Some("/ogret yap Fatura")),
        ("Fatura işini yapar mısın?", Some("/ogret yap Fatura")),
        ("fatura işini yap?", None),
        ("öğrettiğim fatura işini sil?", None),
        ("öğrettiğim fatura işini unut", Some("/ogret sil Fatura")),
        ("sana öğrettiğim fatura işini yap", Some("/ogret yap Fatura")),
        ("sana öğrettiğim haftalık rapor işini sil", Some("/ogret sil haftalık rapor")),
        ("sana öğrettiğim işini yap", None),
        ("sana fatura işini yap", None),
        ("fatura işini sil", None),
        ("temizlik işini yap", None),
        ("işini yap", None),
        ("yeni fatura işini yap", None),
    ] {
        assert_eq!(is_cumlesi(c, || adlar.to_vec()).as_deref(), k, "{c}");
    }
}

// --- parola kasasi ve site dogrulama ---

struct SahteKasa {
    kayitlar: Mutex<std::collections::HashMap<String, String>>,
    sorulan: Mutex<Vec<String>>,
    silinen: Mutex<Vec<String>>,
    cevap: Mutex<Option<String>>,
}
impl SahteKasa {
    fn yeni(cevap: Option<&str>) -> Arc<Self> {
        Arc::new(Self {
            kayitlar: Mutex::default(),
            sorulan: Mutex::default(),
            silinen: Mutex::default(),
            cevap: Mutex::new(cevap.map(String::from)),
        })
    }
}
impl kasa::ParolaKasasi for SahteKasa {
    fn oku(&self, kimlik: &str) -> std::result::Result<Option<kasa::Gizli>, String> {
        Ok(kilit(&self.kayitlar).get(kimlik).map(|s| kasa::Gizli::metinden(s)))
    }
    fn sor_ve_yaz(&self, kimlik: &str, _: &str, _: &str) -> std::result::Result<Option<kasa::Gizli>, String> {
        kilit(&self.sorulan).push(kimlik.to_string());
        let Some(s) = kilit(&self.cevap).clone() else {
            return Ok(None);
        };
        kilit(&self.kayitlar).insert(kimlik.to_string(), s.clone());
        Ok(Some(kasa::Gizli::metinden(&s)))
    }
    fn sil(&self, kimlik: &str) -> std::result::Result<(), String> {
        kilit(&self.kayitlar).remove(kimlik);
        kilit(&self.silinen).push(kimlik.to_string());
        Ok(())
    }
}

#[cfg(windows)]
#[test]
fn tarayici_parola_kaydi_https_siteyi_alir_http_ve_bankayi_reddeder() {
    // 1. HTTPS tarayici: site kaydedilir, sayfa basligi onemli degil.
    let mut k = Kayitta::yeni();
    k.fake.with(|w| {
        w.windows[0].exe = "chrome.exe".into();
        w.windows[0].title = "Herhangi Bir Başlık".into();
        w.doc_url = Some((1, "https://GitHub.com/login?next=1".into()));
        w.focused = Some(parola());
    });
    k.bak();
    k.yaz("gizli123");
    k.tus(ENTER, YOK);
    let is = k.bitir();
    assert!(matches!(&is.adimlar[1].adim, Adim::Parola { site: Some(s), .. } if s == "github.com"), "{is:?}");
    assert!(matches!(&is.adimlar[2].adim, Adim::Tus { kombo, .. } if kombo == "enter"), "{is:?}");
    assert!(!serde_json::to_string(&is).unwrap().contains("gizli123"));

    // 2. HTTP tarayici: elle yapilir.
    let mut k = Kayitta::yeni();
    k.fake.with(|w| {
        w.windows[0].exe = "chrome.exe".into();
        w.doc_url = Some((1, "http://github.com/login".into()));
        w.focused = Some(parola());
    });
    k.bak();
    k.yaz("x");
    assert_eq!(k.bitir().adimlar.last().unwrap().adim, Adim::Elle { neden: Neden::Parola });

    // 3. URL yoksa: elle yapilir.
    let mut k = Kayitta::yeni();
    k.fake.with(|w| {
        w.windows[0].exe = "msedge.exe".into();
        w.doc_url = None;
        w.focused = Some(parola());
    });
    k.bak();
    k.yaz("x");
    assert_eq!(k.bitir().adimlar.last().unwrap().adim, Adim::Elle { neden: Neden::Parola });

    // 4. Banka / CVV / OTP alanlari: her zaman elle yapilir.
    let mut k = Kayitta::yeni();
    k.fake.with(|w| {
        w.windows[0].exe = "chrome.exe".into();
        w.doc_url = Some((1, "https://example.com/pay".into()));
        w.focused = Some(Element { name: "CVV".into(), ..parola() });
    });
    k.bak();
    k.yaz("123");
    assert_eq!(k.bitir().adimlar.last().unwrap().adim, Adim::Elle { neden: Neden::Parola });
}

#[test]
fn parola_ilk_seferde_sorulur_ikincide_kasadan_yazilir_ve_silince_temizlenir() {
    let k = kit(Mode::Drive);
    let yol = std::env::temp_dir().join(format!("ajan-parola-{}.json", std::process::id()));
    let _ = std::fs::remove_file(&yol);
    let sahte = SahteKasa::yeni(Some("GizliSifre!99"));
    let sure = Sureler { oge: Duration::from_millis(200), odak: Duration::from_millis(200), pencere: Duration::from_millis(200), acilis: Duration::from_millis(200) };
    let o = Ogret::kur_kasa(cevre(&k.fake), Some(yol.clone()), sahte.clone(), sure);

    k.fake.with(|w| {
        w.windows[0].exe = "chrome.exe".into();
        w.windows[0].title = "Başka Başlık".into();
        w.doc_url = Some((1, "https://github.com/login".into()));
        w.focused = Some(parola());
    });

    let p = Pencere { exe: "chrome.exe".into(), baslik: "Eski Başlık".into() };
    let is = Is {
        ad: "GitHub".into(),
        pencereler: vec![p],
        adimlar: vec![
            Kayitli { p: Some(0), adim: Adim::Pencere },
            Kayitli { p: Some(0), adim: Adim::Parola { alan: Oge { rol: "field".into(), ad: "Kod".into() }, site: Some("github.com".into()), kimlik: "Ajan:ogret:test1".into() } },
            Kayitli { p: Some(0), adim: Adim::Tus { kombo: "enter".into(), adet: 1, odak: Oge { rol: "field".into(), ad: "Kod".into() } } },
        ],
    };
    assert!(depo::kaydet(&yol, &is, true).unwrap());

    // Ilk calistirma: kasa bos -> sorulur, type_secret ("gizli ...") ile panosuz yazilir ve Enter basilir.
    o.oynat(&k.engine, &k.stop, "GitHub", &|_| {}).unwrap();
    assert_eq!(kilit(&sahte.sorulan).len(), 1);
    let giden = k.fake.sent();
    assert!(giden.iter().all(|s| !s.starts_with("yaz ")), "{giden:?}");
    assert_eq!(giden.last().map(String::as_str), Some("tus enter"));
    let birlesik: String = giden.iter().filter_map(|s| s.strip_prefix("gizli ")).collect();
    assert_eq!(birlesik, "GizliSifre!99");

    // Ikinci calistirma: tekrar sormaz, kasadan okur.
    k.fake.with(|w| w.sent.clear());
    o.oynat(&k.engine, &k.stop, "GitHub", &|_| {}).unwrap();
    assert_eq!(kilit(&sahte.sorulan).len(), 1);

    // Yanlis site: tek karakter bile yazilmaz.
    k.fake.with(|w| {
        w.sent.clear();
        w.doc_url = Some((1, "https://evil-github.com/login".into()));
    });
    assert!(o.oynat(&k.engine, &k.stop, "GitHub", &|_| {}).is_err());
    assert!(k.fake.sent().is_empty());

    // Parola alani degilse: yazilmaz.
    k.fake.with(|w| {
        w.doc_url = Some((1, "https://github.com/login".into()));
        w.focused = Some(alan(9, "Kod"));
    });
    assert!(o.oynat(&k.engine, &k.stop, "GitHub", &|_| {}).is_err());
    assert!(k.fake.sent().is_empty());

    // Silinince kasadaki parola anahtari da silinir.
    o.sil("GitHub").unwrap();
    assert_eq!(*kilit(&sahte.silinen), vec!["Ajan:ogret:test1".to_string()]);
    let _ = std::fs::remove_file(&yol);
}

/// Parola sorulurken pencere basligi degisir.
struct BaslikDegistiren(Fake, &'static str);
impl kasa::ParolaKasasi for BaslikDegistiren {
    fn oku(&self, _: &str) -> std::result::Result<Option<kasa::Gizli>, String> {
        Ok(None)
    }
    fn sor_ve_yaz(&self, _: &str, _: &str, _: &str) -> std::result::Result<Option<kasa::Gizli>, String> {
        self.0.with(|w| w.windows[0].title = self.1.into());
        Ok(Some(kasa::Gizli::metinden("GizliSifre!99")))
    }
    fn sil(&self, _: &str) -> std::result::Result<(), String> {
        Ok(())
    }
}

#[test]
fn parola_sorulurken_yasak_ekrana_donen_pencereye_yazilmaz() {
    for (baslik, yazilir) in [("3D Secure Onay", false), ("Giriş - 2", true)] {
        let k = kit(Mode::Drive);
        let yol = std::env::temp_dir().join(format!("ajan-parola-baslik-{yazilir}-{}.json", std::process::id()));
        let s = Duration::from_millis(200);
        let sure = Sureler { oge: s, odak: s, pencere: s, acilis: s };
        let o = Ogret::kur_kasa(cevre(&k.fake), Some(yol.clone()), Arc::new(BaslikDegistiren(k.fake.clone(), baslik)), sure);
        k.fake.with(|w| w.focused = Some(parola()));
        let alan = Oge { rol: "field".into(), ad: "Kod".into() };
        let is = Is {
            ad: "Giris".into(),
            pencereler: vec![Pencere { exe: "notepad.exe".into(), baslik: "Not".into() }],
            adimlar: vec![Kayitli { p: Some(0), adim: Adim::Parola { alan, site: None, kimlik: "Ajan:ogret:b".into() } }],
        };
        assert!(depo::kaydet(&yol, &is, true).unwrap());
        let r = o.oynat(&k.engine, &k.stop, "Giris", &|_| {});
        assert_eq!(!k.fake.sent().is_empty(), yazilir, "{baslik}: {r:?}");
        let _ = std::fs::remove_file(&yol);
    }
}

#[test]
fn parola_iptal_edilirse_ve_degistirilirse_dogru_davranir() {
    let k = kit(Mode::Drive);
    let yol = std::env::temp_dir().join(format!("ajan-parola-iptal-{}.json", std::process::id()));
    let _ = std::fs::remove_file(&yol);
    let sahte = SahteKasa::yeni(None);
    let sure = Sureler { oge: Duration::from_millis(150), odak: Duration::from_millis(150), pencere: Duration::from_millis(150), acilis: Duration::from_millis(150) };
    let o = Ogret::kur_kasa(cevre(&k.fake), Some(yol.clone()), sahte.clone(), sure);

    k.fake.with(|w| w.focused = Some(parola()));
    let eski = Kayit {
        pencereler: vec![Pencere { exe: "notepad.exe".into(), baslik: "Not".into() }],
        adimlar: vec![Kayitli { p: Some(0), adim: Adim::Parola { alan: Oge { rol: "field".into(), ad: "Kod".into() }, site: None, kimlik: "Ajan:ogret:eski".into() } }],
        atlanan: 0,
        son: Bitis::Kullanici,
    };
    *kilit(&o.0.durum) = Durum::Adsiz(eski);
    assert!(o.bitir(Some("Giris")).unwrap().contains("1 parola adımı"));
    assert!(o.oynat(&k.engine, &k.stop, "Giris", &|_| {}).unwrap_err().contains("girilmedi"));
    assert!(k.fake.sent().is_empty());

    // Ayni adla degistirilince eski anahtar kasadan silinir.
    let yeni = Kayit {
        pencereler: vec![Pencere { exe: "notepad.exe".into(), baslik: "Not".into() }],
        adimlar: vec![Kayitli { p: Some(0), adim: yaz("tamam") }],
        atlanan: 0,
        son: Bitis::Kullanici,
    };
    *kilit(&o.0.durum) = Durum::Adsiz(yeni);
    o.degistir("Giris").unwrap();
    assert_eq!(*kilit(&sahte.silinen), vec!["Ajan:ogret:eski".to_string()]);
    let _ = std::fs::remove_file(&yol);
}
