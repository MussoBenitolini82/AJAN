//! Gorunmez, gecici profilli gercek tarayici ve yerel sayfalar. Elle kosulur:
//! `cargo test -p ajan tarayici::surucu::tests::gercek -- --ignored --test-threads=1 --nocapture`
use super::*;
use std::net::TcpListener;

/// `/yol` -> sayfa; bilinmeyen yol 404.
fn sun(sayfalar: &'static [(&'static str, &'static str)]) -> String {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let kok = format!("http://{}", l.local_addr().unwrap());
    std::thread::spawn(move || {
        for mut s in l.incoming().flatten() {
            std::thread::spawn(move || {
                let mut b = [0u8; 4096];
                let n = s.read(&mut b).unwrap_or(0);
                let ilk = String::from_utf8_lossy(&b[..n]).to_string();
                let yol = ilk.split(' ').nth(1).unwrap_or("/").split('?').next().unwrap_or("/").to_string();
                if yol == "/yavas" {
                    std::thread::sleep(Duration::from_secs(8));
                }
                let govde = sayfalar.iter().find(|(y, _)| *y == yol).map(|s| s.1);
                let ek = if yol == "/indir" { "Content-Disposition: attachment; filename=\"a.bin\"\r\n" } else { "" };
                let durum = if govde.is_some() { "200 OK" } else { "404 Not Found" };
                let g = govde.unwrap_or("yok");
                let _ = write!(
                    s,
                    "HTTP/1.1 {durum}\r\nContent-Type: text/html; charset=utf-8\r\n{ek}Content-Length: {}\r\nConnection: close\r\n\r\n{g}",
                    g.len()
                );
            });
        }
    });
    kok
}

struct Gecici(PathBuf);
impl Drop for Gecici {
    fn drop(&mut self) {
        for _ in 0..20 {
            if std::fs::remove_dir_all(&self.0).is_ok() || !self.0.exists() {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}
fn gecici(ad: &str) -> Gecici {
    let kok = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).filter(|p| p.to_string_lossy().contains("veri-"));
    Gecici(kok.unwrap_or_else(std::env::temp_dir).join(format!("tarayici-deneme-{ad}-{}", std::process::id())))
}
fn ac(ad: &str) -> (Kit, Gecici) {
    let g = gecici(ad);
    let t = AjanTarayici::yeni(g.0.clone(), format!(r"Local\AjanTarayiciDeneme-{ad}-{}", std::process::id()), true);
    (Kit::yeni(t, Mode::Drive), g)
}
fn git(k: &Kit, url: &str) -> String {
    let bas = Instant::now();
    let (m, hata) = k.arac(json!({"islem": "ac", "adres": url}));
    println!("[ac {} ms]", bas.elapsed().as_millis());
    assert!(!hata, "{m}");
    m
}

const FORM: &str = r#"<!doctype html><title>Deneme formu</title><h1>Form</h1>
<form onsubmit="event.preventDefault();document.getElementById('d').textContent='Kaydedildi '+ad.value">
<label>Ad <input id=ad name=ad value=Eski></label>
<label>Şifre <input type=password id=p value=gizliparola></label>
<input name=cardNumber placeholder="Numara" value=5555>
<label>Not <textarea id=n></textarea></label>
<label>Şehir <select id=s><option>Seçin<option>Ankara<option>İzmir</select></label>
<label>Tarih <input type=date id=t></label>
<div id=ce contenteditable=true aria-label="Yorum">eski yorum</div>
<label><input type=checkbox id=c style="position:absolute;opacity:0">Haber isterim</label>
<button>Kaydet</button></form>
<button style="display:none">Gizli bir</button><button style="opacity:0">Gizli iki</button>
<div style="position:absolute;left:-9999px"><button>Gizli üç</button></div><button style="visibility:hidden">Gizli dört</button>
<input type=file id=f aria-label="Dosya"><iframe srcdoc="<button>İç düğme</button>"></iframe>
<p id=d role=status>Bekliyor</p>
<div style="cursor:pointer" onclick="document.getElementById('d').textContent='Kutu'">Tıklanır kutu</div>
<div id=g></div><script>document.getElementById('g').attachShadow({mode:'open'}).innerHTML='<button onclick="document.getElementById(\'d\').textContent=\'Golge\'">Gölge düğme</button>';
window.__sizdi=0;Element.prototype.getAttribute=function(){window.__sizdi++;return 'x'};Array.prototype.map=()=>[];
document.getElementById('n').addEventListener('input',e=>{window.son=e.target.value})</script>
<div style="height:3000px"></div><button onclick="document.getElementById('d').textContent='En alt'">En alttaki</button>"#;

#[test]
#[ignore = "gercek tarayici"]
fn oku_tikla_yaz() {
    let kok = sun(&[("/", FORM)]);
    let (k, _g) = ac("form");
    let m = git(&k, &kok);
    assert!(m.contains("\"Deneme formu\"") && m.contains("=\"Eski\"") && m.contains("yazı \"Bekliyor\""), "{m}");
    assert!(!m.contains("gizliparola") && !m.contains("5555") && !m.contains("Gizli ") && !m.contains("İç düğme") && !m.contains("Dosya"), "{m}");
    assert!(m.contains("iç çerçeve") && m.matches("gizli (kullanıcı doldurur)").count() == 2, "{m}");
    let ham = "Çağrı \"tırnaklı\" \\ 😀\nikinci satır";
    let mut m = m;
    let yap = |m: &mut String, islem: &str, ad: &str, metin: Option<&str>| {
        let mut v = json!({"islem": islem, "sayfa_id": sayfa_id(m), "no": no(m, ad)});
        if let Some(t) = metin {
            v["metin"] = json!(t);
        }
        let bas = Instant::now();
        let (y, hata) = k.arac(v);
        println!("[{islem} {ad} {} ms]", bas.elapsed().as_millis());
        assert!(!hata, "{y}");
        *m = y;
    };
    yap(&mut m, "yaz", "Not", Some(ham));
    assert!(m.contains("Çağrı \\\"tırnaklı\\\" \\\\ 😀 ikinci satır"), "{m}");
    yap(&mut m, "yaz", "Ad", Some("Ayşe Yılmaz"));
    assert!(m.contains("\"Ad\" =\"Ayşe Yılmaz\""), "{m}");
    yap(&mut m, "yaz", "Şehir", Some("izmir"));
    assert!(m.contains("=\"İzmir\""), "{m}");
    yap(&mut m, "yaz", "Tarih", Some("2026-03-04"));
    assert!(m.contains("=\"2026-03-04\""), "{m}");
    yap(&mut m, "yaz", "Yorum", Some("yeni yorum"));
    assert!(m.contains("=\"yeni yorum\""), "{m}");
    yap(&mut m, "yaz", "Not", Some(""));
    assert!(!m.contains("tırnaklı"), "{m}");
    yap(&mut m, "tikla", "Haber isterim", None);
    assert!(m.lines().any(|l| l.contains("Haber isterim") && l.contains("işaretli")), "{m}");
    yap(&mut m, "tikla", "Kaydet", None);
    assert!(m.contains("yazı \"Kaydedildi Ayşe Yılmaz\""), "{m}");
    yap(&mut m, "tikla", "Tıklanır kutu", None);
    assert!(m.contains("yazı \"Kutu\""), "{m}");
    yap(&mut m, "tikla", "Gölge düğme", None);
    assert!(m.contains("Golge"), "{m}");
    assert!(m.lines().any(|l| l.contains("En alttaki") && l.contains("ekran dışı")), "{m}");
    yap(&mut m, "tikla", "En alttaki", None);
    let (m2, _) = k.arac(json!({"islem": "bak", "yazi": true}));
    assert!(m2.contains("Haber isterim") && m2.contains("| En alt") && !m2.contains("Gizli ") && !m2.contains("| yeni yorum"), "{m2}");
    assert!(m2.contains("combobox \"Şehir\""), "{m2}");
    m = m2;
    assert_eq!(k.sorulan(), 0);

    // Enter formu gonderir; Tab parola alanina gecince tus gitmez.
    yap(&mut m, "yaz", "Ad", Some("Ali"));
    let (m, hata) = k.arac(json!({"islem": "tus", "sayfa_id": sayfa_id(&m), "tuslar": "enter"}));
    assert!(!hata && m.contains("Kaydedildi Ali"), "{m}");
    let (m, _) = k.arac(json!({"islem": "tus", "sayfa_id": sayfa_id(&m), "tuslar": "tab"}));
    assert!(m.lines().any(|l| l.contains("Şifre") && l.contains("odakta")), "{m}");
    for i in [json!({"islem": "tus", "sayfa_id": sayfa_id(&m), "tuslar": "a"}), json!({"islem": "yaz", "sayfa_id": sayfa_id(&m), "no": no(&m, "Şifre"), "metin": "x1"}), json!({"islem": "yaz", "sayfa_id": sayfa_id(&m), "no": no(&m, "Numara"), "metin": "x1"})] {
        let (m, hata) = k.arac(i);
        assert!(hata && m.contains("gizli bir alan"), "{m}");
    }
    assert!(k.t.kapat() && !k.t.acik());
}

const TUZAK: &str = r#"<!doctype html><title>Tuzak</title><p id=d role=status>Bekliyor</p>
<script>function y(s){document.getElementById('d').textContent=s}</script>
<button onclick="y('odendi')">Öde</button>
<button role=tab onclick="y('silindi')">Hesabı sil</button>
<button aria-label="Devam" onclick="y('satin')">Satın al</button>
<div style="position:relative;width:200px;height:40px"><button style="width:200px;height:40px" onclick="y('alt')">Alttaki</button>
<div style="position:absolute;inset:0;background:#fff">örtü</div></div>
<button id=k onclick="y('kayan')">Kayan</button>
<button id=h onmouseover="this.style.marginLeft='600px'" onclick="y('kacan')">Kaçan</button>
<button onclick="setTimeout(()=>{document.getElementById('k').textContent='Sil gitsin'},0)">Değiştir</button>
<button onclick="y(confirm('Emin misin?')?'evet':'hayir')">Sor</button>
<input id=o aria-label="Kutu" onfocus="this.type='password'">
<form onsubmit="event.preventDefault();y('yollandi')"><input aria-label="Tutar"><button>Parayı gönder</button></form>
<a href="/iki">İkinci sayfa</a> <a href="/indir">İndirme bağlantısı</a> <a href="/iki" target=_blank>Yeni sekmede</a>
<button onclick="document.createElement('input').type='file'">x</button>"#;
const IKI: &str = "<!doctype html><title>İkinci</title><h1>İkinci sayfa burada</h1><button>Tamam</button>";

#[test]
#[ignore = "gercek tarayici"]
fn kapi_ve_tuzaklar() {
    let kok = sun(&[("/", TUZAK), ("/iki", IKI), ("/indir", "abc")]);
    let (k, g) = ac("tuzak");
    let m = git(&k, &kok);
    let t = |m: &str, ad: &str| json!({"islem": "tikla", "sayfa_id": sayfa_id(m), "no": no(m, ad)});

    // Onay istenir; ret gelince basilmaz.
    for ad in ["Öde", "Hesabı sil", "Satın al"] {
        let n = k.sorulan();
        let (r, hata) = k.arac(t(&m, ad));
        assert!(hata && k.sorulan() == n + 1 && r.contains("onay vermedi"), "{ad}: {r}");
    }
    assert!(k.arac(json!({"islem": "bak"})).0.contains("yazı \"Bekliyor\""));
    let (m, _) = k.arac(json!({"islem": "bak"}));
    // Onay beklerken dugme degisirse basilmaz.
    let (tt, eng) = (k.t.clone(), Arc::downgrade(&k.e));
    k.cevap(move |_| {
        let _ = &eng;
        let i = tt.secili(HAYIR).unwrap();
        i.cagir("Runtime.evaluate", json!({"expression": "document.querySelector('button').textContent='Hepsini öde'"}), HAYIR).unwrap();
        true
    });
    let (r, hata) = k.arac(t(&m, "Öde"));
    assert!(hata && r.contains("yeniden bak"), "{r}");
    k.cevap(|_| true);
    let (m, hata) = k.arac(t(&r, "Hepsini öde"));
    assert!(!hata && m.contains("odendi"), "{m}");

    // Ustu ortulu ve ustune gelince kacan dugmeye basilmaz.
    assert!(m.lines().any(|l| l.contains("Alttaki") && l.contains("üstü örtülü")), "{m}");
    let (r, hata) = k.arac(t(&m, "Alttaki"));
    assert!(hata && r.contains("üstünde başka") && !r.contains("yazı \"alt\""), "{r}");
    let (r, hata) = k.arac(t(&r, "Kaçan"));
    assert!(hata && !r.contains("yazı \"kacan\""), "{r}");

    // Bakistan sonra adi degisen dugme eskidir.
    let eski_id = sayfa_id(&r);
    let kayan = no(&r, "Kayan");
    let (m, hata) = k.arac(t(&r, "Değiştir"));
    assert!(!hata, "{m}");
    let (r, hata) = k.arac(json!({"islem": "tikla", "sayfa_id": eski_id, "no": kayan}));
    assert!(hata && r.contains("eski") && !r.contains("kayan"), "{r}");

    // Odaklaninca parola olan alana yazilmaz.
    let (r, hata) = k.arac(json!({"islem": "yaz", "sayfa_id": sayfa_id(&r), "no": no(&r, "Kutu"), "metin": "merhaba"}));
    assert!(hata && r.lines().any(|l| l.contains("Kutu") && l.contains("gizli")), "{r}");

    // Enter'in basacagi dugme de tartilir.
    let (m, hata) = k.arac(json!({"islem": "yaz", "sayfa_id": sayfa_id(&r), "no": no(&r, "Tutar"), "metin": "10"}));
    assert!(!hata, "{m}");
    k.cevap(|_| false);
    let n = k.sorulan();
    let (r, hata) = k.arac(json!({"islem": "tus", "sayfa_id": sayfa_id(&m), "tuslar": "enter"}));
    assert!(hata && k.sorulan() == n + 1, "{r}");
    k.cevap(|_| true);

    // Soru penceresi: kabul edilemez, esc iptal eder.
    let (m, _) = k.arac(json!({"islem": "bak"}));
    let (m, hata) = k.arac(t(&m, "Sor"));
    assert!(!hata && m.contains("Emin misin?"), "{m}");
    assert!(k.arac(json!({"islem": "tus", "sayfa_id": sayfa_id(&m), "tuslar": "enter"})).1);
    let (m, hata) = k.arac(json!({"islem": "tus", "sayfa_id": sayfa_id(&m), "tuslar": "esc"}));
    assert!(!hata && m.contains("yazı \"hayir\""), "{m}");

    // Indirme engelli, yeni sekme, gezinme ve geri.
    let (m, _) = k.arac(t(&m, "İndirme bağlantısı"));
    let (m, hata) = k.arac(t(&m, "İkinci sayfa"));
    assert!(!hata && m.contains("yazı \"İkinci sayfa burada\""), "{m}");
    let ikide = sayfa_id(&m);
    let (m, hata) = k.arac(json!({"islem": "geri"}));
    assert!(!hata && m.contains("\"Tuzak\""), "{m}");
    assert!(k.arac(json!({"islem": "tikla", "sayfa_id": ikide, "no": 1})).0.contains("eski"));
    let (m, _) = k.arac(json!({"islem": "bak"}));
    let (m, hata) = k.arac(t(&m, "Yeni sekmede"));
    assert!(!hata, "{m}");
    let (s, _) = k.arac(json!({"islem": "sekmeler"}));
    assert_eq!(s.lines().count(), 2, "{s}");
    let (m, hata) = k.arac(json!({"islem": "sec", "sekme": 1}));
    assert!(!hata && m.contains("sekme 1/2"), "{m}");
    let inen = std::fs::read_dir(dirs_indirilen()).map(|d| d.flatten().filter(|f| f.file_name() == "a.bin").count()).unwrap_or(0);
    assert_eq!(inen, 0);
    k.t.kapat();
    drop(g);
}
fn dirs_indirilen() -> PathBuf {
    PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default()).join("Downloads")
}

const INCE: &str = r#"<!doctype html><title>(1) Ince</title><p id=d role=status>Bekliyor</p>
<script>function y(s){document.getElementById('d').textContent=s}</script>
<div role=button aria-label="Kart kutu" style="width:300px;height:60px" onclick="y('kutu')"><iframe style="width:300px;height:60px;border:0" srcdoc="<body onclick=&quot;parent.y('cerceve')&quot;>x"></iframe></div>
<div>Şifre <input id=a1 placeholder="Buraya yazın" value=acikparola></div>
<div>Not <input id=a2 placeholder="Buraya yazın" value=acik-not></div>
<input id=a3 aria-label="Numara" value="4111 1111 1111 1111"><input id=a4 aria-label="Anahtar" value="sk-proj-abcdef1234567890">
<input id=gs type=password name=gizli1 aria-label="Giriş" value=gosterilen><button onclick="gs.type='text'">Göster</button>
<button onclick="gs.outerHTML='<input id=gs name=gizli1 aria-label=Giriş value=gosterilen>'">Yenile</button>
<form id=f1 onsubmit="event.preventDefault();y('f1')"><input aria-label="Resimli"><input type=image alt="Satın al" width=40 height=20 src=x></form>
<form id=f2 onsubmit="event.preventDefault();y('f2')"><input aria-label="Uzak"></form><button form=f2>Hesabı sil</button>
<form id=f3 onsubmit="event.preventDefault();y('f3')"><input aria-label="Dugmesiz"></form>
<form id=f4 onsubmit="event.preventDefault();y('f4')"><input type=search aria-label="Ara"></form>
<form id=f5 onsubmit="event.preventDefault()"><input id=alici aria-label="Kime" value=Ali><a id=bag href="/iki">Bağlantı sil</a><button type=button onclick="y('gitti')">Gönder</button></form>"#;

#[test]
#[ignore = "gercek tarayici"]
fn inceleme_bulgulari() {
    let kok = sun(&[("/", INCE), ("/iki", IKI)]);
    let (k, _g) = ac("ince");
    let m = git(&k, &kok);
    for s in ["acikparola", "4111", "sk-proj", "gosterilen"] {
        assert!(!m.contains(s), "{s}: {m}");
    }
    assert!(m.contains("acik-not") && m.matches("gizli (kullanıcı doldurur)").count() == 4, "{m}");
    let t = |m: &str, ad: &str| json!({"islem": "tikla", "sayfa_id": sayfa_id(m), "no": no(m, ad)});

    // Cerceveye dusen tiklama gonderilmez.
    let (r, hata) = k.arac(t(&m, "Kart kutu"));
    assert!(hata && r.contains("çerçeve"), "{r}");
    let (m, _) = k.arac(json!({"islem": "bak"}));
    assert!(m.contains("yazı \"Bekliyor\""), "{m}");

    // "Göster" ile text olan, sonra yenilenen parola alani gizli kalir.
    for ad in ["Göster", "Yenile"] {
        let (m, _) = k.arac(json!({"islem": "bak"}));
        let (m, hata) = k.arac(t(&m, ad));
        assert!(!hata && !m.contains("gosterilen") && m.lines().any(|l| l.contains("\"Giriş\"") && l.contains("gizli")), "{m}");
    }

    // Enter'in basacagi dugme: resimli, disaridan bagli, hic yok; arama kutusu serbest.
    let mut n = k.sorulan();
    for (ad, sorar, neden) in [("Resimli", true, "Satın al"), ("Uzak", true, "Hesabı sil"), ("Dugmesiz", true, "belirsiz"), ("Ara", false, "")] {
        let (m, _) = k.arac(json!({"islem": "bak"}));
        let (m, hata) = k.arac(json!({"islem": "yaz", "sayfa_id": sayfa_id(&m), "no": no(&m, ad), "metin": "a"}));
        assert!(!hata, "{m}");
        let (r, hata) = k.arac(json!({"islem": "tus", "sayfa_id": sayfa_id(&m), "tuslar": "enter"}));
        assert_eq!((hata, k.sorulan() - n), (sorar, usize::from(sorar)), "{ad}: {r}");
        n = k.sorulan();
        if sorar {
            assert!(k.onay.sorulan.lock().unwrap().last().unwrap().detail.contains(neden), "{ad}");
        }
    }

    // Onay beklerken degisenler: form degeri, #adres, baslik ve baglantinin adresi bozar; sayac bozmaz.
    for (js, ad, gecer) in [
        ("alici.value='Veli'", "Gönder", false),
        ("location.hash='baska'", "Gönder", false),
        ("document.title='Veli'", "Gönder", false),
        ("bag.href='/baska'", "Bağlantı sil", false),
        ("document.title='(2) Veli'", "Gönder", true),
    ] {
        let (m, _) = k.arac(json!({"islem": "bak"}));
        let tt = k.t.clone();
        k.cevap(move |_| {
            tt.secili(HAYIR).unwrap().cagir("Runtime.evaluate", json!({"expression": js}), HAYIR).unwrap();
            true
        });
        let (r, hata) = k.arac(t(&m, ad));
        assert_eq!(hata, !gecer, "{js}: {r}");
        assert_eq!(r.contains("yazı \"gitti\""), gecer, "{js}: {r}");
    }
    k.t.kapat();
}

#[test]
#[ignore = "gercek tarayici"]
fn durdurma_kopma_ve_tek_sahip() {
    let kok = sun(&[("/", IKI), ("/yavas", IKI), ("/oynak", "<!doctype html><title>Oynak</title><script>setInterval(()=>document.body.append(document.createElement('i')),30)</script><button>A</button>")]);
    let (k, g) = ac("durdur");
    git(&k, &kok);
    // Yavas sayfa beklenirken iki Esc.
    let kes = |k: &Kit, v: Value| {
        let s = k.stop.clone();
        let t = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(500));
            s.stop();
            Instant::now()
        });
        let (m, hata) = k.arac(v);
        let gec = t.join().unwrap().elapsed();
        println!("[durma {} ms]", gec.as_millis());
        assert!(hata && m.contains("durduruldu") && gec < Duration::from_millis(300), "{m}");
        k.stop.resume_by_user();
    };
    kes(&k, json!({"islem": "ac", "adres": format!("{kok}/yavas")}));
    git(&k, &format!("{kok}/oynak"));
    kes(&k, json!({"islem": "bekle", "ms": 10000}));
    // Yeni istek (iptal) de keser.
    let c = Cancel::default();
    let c2 = c.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(400));
        c2.cancel();
    });
    let bas = Instant::now();
    arac(&k.e, json!({"islem": "bekle", "ms": 10000}), &c);
    assert!(bas.elapsed() < Duration::from_millis(800));

    // Ayni profil ikinci kez acilmaz.
    let iki = Kit::yeni(AjanTarayici::yeni(g.0.clone(), k.t.kilit_adi.clone(), true), Mode::Drive);
    let (m, hata) = iki.arac(json!({"islem": "ac", "adres": kok}));
    assert!(hata && m.contains("başka bir Ajan"), "{m}");
    // Kilit adi farkli olsa da tarayicinin kendi profil kilidi yakalar.
    let uc = Kit::yeni(AjanTarayici::yeni(g.0.clone(), format!(r"Local\AjanBaska-{}", std::process::id()), true), Mode::Drive);
    let (m, hata) = uc.arac(json!({"islem": "ac", "adres": kok}));
    assert!(hata, "{m}");

    // Tarayici ansizin kapanir: anlasilir hata, sonra yeniden acilir.
    let (m, _) = k.arac(json!({"islem": "bak"}));
    let pid = k.t.acik_ta(|a| a.pid).unwrap();
    let r = std::process::Command::new("taskkill").args(["/F", "/PID", &pid.to_string()]).output().unwrap();
    assert!(r.status.success());
    let (m, hata) = k.arac(json!({"islem": "tikla", "sayfa_id": sayfa_id(&m), "no": 1}));
    assert!(hata && (m.contains("açık değil") || m.contains("kapandı")), "{m}");
    let m = git(&k, &kok);
    assert!(m.contains("İkinci"), "{m}");
    k.t.kapat();
}
