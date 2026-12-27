use super::olcum::*;
use super::*;
use std::cell::{Cell, RefCell};

fn klasor(ad: &str) -> PathBuf {
    let k = std::env::temp_dir().join(format!("ajan-ses-ayar-{ad}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&k);
    std::fs::create_dir_all(&k).unwrap();
    k
}

/// Cumlesinin sirasini tasiyan sahte ses; `sahte_cevir` onu geri okur.
fn sahte_ses(i: usize) -> Vec<f32> {
    let mut v = vec![0.5; 16_000 * 4];
    v[0] = i as f32 / 100.0;
    v
}

fn sahte_sira(pcm: &[f32]) -> usize {
    (pcm[0] * 100.0).round() as usize
}

fn ornekler(n: usize) -> Vec<Ornek> {
    (0..n)
        .map(|i| Ornek {
            metin: CUMLELER[i].metin.into(),
            ekran: CUMLELER[i].ekran.iter().map(|s| s.to_string()).collect(),
            pcm: sahte_ses(i),
        })
        .collect()
}

// --- karsilastirma -------------------------------------------------------

#[test]
fn yazim_farki_hata_sayilmaz() {
    for (a, b) in [
        ("Derinliği otuz milimetre yap.", "derinliği 30 mm yap"),
        ("Sesi yüzde kırk yap.", "Sesi %40 yap"),
        ("Yirmi beş milim daire", "25 mm daire"),
        ("yirmibeş", "25"),
        ("on iki", "12"),
        ("toplantı üçte", "Toplantı 3'te."),
        ("yüz yirmi beş", "125"),
        ("iki yüz elli", "250"),
        ("iki bin on", "2010"),
        ("WhatsApp'ı aç", "whatsappı aç!"),
        ("30mm", "otuz milimetre"),
    ] {
        assert_eq!(sozcukler(a), sozcukler(b), "{a} / {b}");
    }
    for (a, b) in [("iki üç", "5"), ("on iki", "10"), ("yirmi otuz", "50"), ("Line'a tıkla", "Layna tıkla"), ("üç", "dört")] {
        assert_ne!(sozcukler(a), sozcukler(b), "{a} / {b}");
    }
    let h = |a: &str, b: &str| sozcuk_hatasi(&sozcukler(a), &sozcukler(b));
    assert_eq!(h("Line aracını seç.", "line aracını seç"), 0);
    assert_eq!(h("Line aracını seç", "layn aracını seç"), 1);
    assert_eq!(h("Line aracını seç", ""), 3);
    assert_eq!(h("aç", "hadi aç artık"), 2);
}

#[test]
fn anlam_komutu_karsilastirir() {
    for x in CUMLELER {
        let bozulmamis = x.metin.trim_end_matches('.').replace("on iki", "12").replace("otuz milimetre", "30 mm");
        assert_eq!(anlam(x.metin), anlam(&bozulmamis), "{}", x.metin);
    }
    for (a, b, ayni) in [
        ("Chrome'u aç", "Chrome aç.", true),
        ("SolidWorks'ü aç", "SolidOrg Saç", true),
        ("Ayşe'ye WhatsApp'tan geliyorum yaz", "Ayşe'ye WhatsApp'tan geliyorum yaz.", true),
        ("Müziği duraklat", "Müziği kapat", false),
        ("Chrome'u aç", "Chrome'u kapat", false),
        ("WhatsApp'ta Ayşe'ye geliyorum yaz", "WhatsApp'ta Ayşe'ye gelmiyorum yaz", false),
        ("WhatsApp'ta Ayşe'ye geliyorum yaz", "WhatsApp'ta Ali'ye geliyorum yaz", false),
        ("Line aracını seç", "Layn aracını seç", false),
    ] {
        assert_eq!(anlam(a) == anlam(b), ayni, "{a} / {b}: {} / {}", anlam(a), anlam(b));
    }
}

#[test]
fn cok_atlanirsa_atlananlar_yeniden_sorulur() {
    let d = std::env::temp_dir().join(format!("ajan-ses-atla-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    for i in 0..CUMLELER.len() {
        atla(&d, i).unwrap();
    }
    assert_eq!(siradaki(&d), None);
    atlananlari_ac(&d);
    assert_eq!(siradaki(&d), Some(0));
    atla(&d, 0).unwrap();
    atlananlari_ac(&d);
    assert_eq!(siradaki(&d), Some(1), "sorulacak varken atlanan korunur");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn olumsuz_ve_gecmis_soz_ayari_baslatmaz() {
    for m in ["sesimi ayarlama", "sesimi ayarladım"] {
        assert_eq!(cumle_durumla(m, false), None, "{m}");
    }
    assert_eq!(cumle_durumla("sesimi ayarlan", false), Some(""));
}

#[test]
fn okunan_cumleler_ipucunda_yok() {
    for b in IPUCU_BICIMLERI {
        let ip = fold(&crate::sesli::ses_ipucu(b).unwrap_or_default());
        for c in CUMLELER {
            assert!(!ip.contains(fold(c.metin).trim_end_matches('.')), "{b}: {}", c.metin);
        }
    }
    assert_eq!(crate::sesli::ses_ipucu("yok"), None);
    // Elle bozulan ayar bugunku davranisa duser.
    assert_eq!(crate::sesli::ses_ipucu("???"), crate::sesli::ses_ipucu("tam"));
    assert_ne!(crate::sesli::ses_ipucu("terim"), crate::sesli::ses_ipucu("tam"));
    assert_eq!(CUMLELER.len(), 25);
}

// --- secim ---------------------------------------------------------------

fn olcum(hata: &[u32], ms: u64) -> Olcum {
    Olcum {
        duyulan: hata.iter().map(|_| String::new()).collect(),
        hata: hata.to_vec(),
        dogru: hata.iter().map(|h| *h == 0).collect(),
        sure: Duration::from_millis(ms),
    }
}

#[test]
fn yalniz_belirgin_ve_tutarli_kazanc_secilir() {
    let eski: Vec<u32> = (0..24).map(|i| u32::from(i % 3 == 0)).collect(); // 8 hata, iki yariya dagilmis
    let e = olcum(&eski, 200);
    assert!(belirgin_iyi(&olcum(&[0; 24], 200), &e));
    assert!(belirgin_iyi(&olcum(&[0; 24], 300), &e));
    assert!(!belirgin_iyi(&olcum(&[0; 24], 320), &e), "yavas");
    assert!(!belirgin_iyi(&e.clone(), &e), "ayni");
    // Butun kazanc tek yarida.
    let tek: Vec<u32> = eski.iter().enumerate().map(|(i, h)| if i % 2 == 0 { 0 } else { *h }).collect();
    assert!(!belirgin_iyi(&olcum(&tek, 200), &e), "tek yari");
    // Kazanc kadar kayip.
    let kayma: Vec<u32> = eski.iter().map(|h| 1 - h).collect();
    assert!(!belirgin_iyi(&olcum(&kayma, 200), &e), "bozan");
    // Tek cumledeki buyuk fark tutarli kazanc degildir.
    let mut b = vec![0; 24];
    (b[0], b[1]) = (6, 1);
    assert!(!belirgin_iyi(&olcum(&[0; 24], 200), &olcum(&b, 200)), "tek cumle");
    // Az ornek.
    assert!(!belirgin_iyi(&olcum(&[0; 10], 200), &olcum(&[1; 10], 200)));
}

/// Gercekte ayni iyilikteki adaylar sansla secilmemeli.
#[test]
fn sansla_iyi_gorunen_aday_nadiren_secilir() {
    let mut t = 12345u64;
    let mut rast = move || {
        t = t.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (t >> 33) as f64 / (1u64 << 31) as f64
    };
    let mut secilen = 0;
    const DENEME: usize = 2000;
    for _ in 0..DENEME {
        // Kimi cumle zordur; butun ayarlar ayni zorlukla karsilasir.
        let zorluk: Vec<f64> = (0..25).map(|_| if rast() < 0.4 { 0.6 } else { 0.05 }).collect();
        let mut olc = || olcum(&zorluk.iter().map(|z| u32::from(rast() < *z) + u32::from(rast() < z / 3.0)).collect::<Vec<_>>(), 200);
        let e = olc();
        secilen += usize::from((0..9).any(|_| belirgin_iyi(&olc(), &e)));
    }
    let oran = secilen as f64 / DENEME as f64;
    println!("dokuz es degerli adaydan biri secildi: %{:.1}", oran * 100.0);
    assert!(oran < 0.05, "{oran}");
}

/// `bozuk(ayar, cumle)`: o ayarla cumlenin son sozcugu yanlis duyulur.
fn sahte_sec(
    n: usize,
    modeller: &[&str],
    olculur: bool,
    bozuk: &dyn Fn(&SesAyari, usize) -> bool,
    hata: &dyn Fn(&SesAyari) -> Option<String>,
) -> (Result<Karar, String>, Vec<SesAyari>) {
    let denenen = RefCell::new(Vec::new());
    let modeller: Vec<String> = modeller.iter().map(|m| m.to_string()).collect();
    let r = sec(&SesAyari::default(), &modeller, &|| olculur, &ornekler(n), &mut |a, pcm| {
        if denenen.borrow().last() != Some(a) {
            denenen.borrow_mut().push(a.clone());
        }
        if let Some(e) = hata(a) {
            return Err(e);
        }
        let i = sahte_sira(pcm);
        let m = CUMLELER[i].metin;
        Ok(if bozuk(a, i) { format!("{} zırt", m.rsplit_once(' ').unwrap().0) } else { m.into() })
    }, &|_, _| {});
    (r, denenen.into_inner())
}

#[test]
fn adaylar_denenir_en_iyisi_secilir() {
    let yok = |_: &SesAyari| None;
    // Hicbir ayar fark etmiyor: bugunku kalir; her aday bir kez denenir.
    let (k, d) = sahte_sec(25, &["ggml-b.bin"], true, &|_, i| i % 3 == 0, &yok);
    let k = k.unwrap();
    assert!(k.yeni.is_none());
    assert_eq!(k.eski.dogru_sayisi(), 16);
    assert_eq!(d.len(), 1 + 2 + 1 + 1 + 3 + 1, "{d:?}");
    // Gurultu temizleme tek basina duzeltiyor.
    let (k, _) = sahte_sec(25, &[], true, &|a, i| !a.gurultu && i % 3 == 0, &yok);
    let (a, o) = k.unwrap().yeni.unwrap();
    assert_eq!((a, o.dogru_sayisi()), (SesAyari { gurultu: true, ..Default::default() }, 25));
    // Ikisi de yarisini duzeltiyor: birlikte denenir ve secilir.
    let (k, _) = sahte_sec(25, &["ggml-b.bin"], true, &|a, i| {
        (a.model.is_none() && i % 6 < 2) || (a.isin != 5 && i % 6 == 2) || (a.isin != 5 && i % 6 == 5)
    }, &yok);
    let (a, _) = k.unwrap().yeni.unwrap();
    assert_eq!((a.isin, a.model.as_deref()), (5, Some("ggml-b.bin")));
    // Eski DLL'de isin sayisi ve ipucusuz calisma denenmez.
    let (_, d) = sahte_sec(25, &[], false, &|_, _| false, &yok);
    assert!(d.iter().all(|a| a.isin == 3 && a.ipucu != "yok"));
    // Yuklenemeyen model elenir, olcum surer; iptal ve simdiki ayarin hatasi olcumu bitirir.
    let (k, _) = sahte_sec(25, &["ggml-bozuk.bin"], true, &|_, _| false, &|a| a.model.as_ref().map(|_| "açılamadı".into()));
    assert!(k.unwrap().yeni.is_none());
    let (k, d) = sahte_sec(25, &[], true, &|_, _| false, &|a| (a.isin == 1).then(|| BIRAKILDI.into()));
    assert_eq!((k.err().as_deref(), d.len()), (Some(BIRAKILDI), 2));
    let (k, _) = sahte_sec(25, &[], true, &|_, _| false, &|_| Some("dll yok".into()));
    assert_eq!(k.err().as_deref(), Some("dll yok"));
}

#[test]
fn ekran_cozucusu_kazandirirsa_acilir() {
    let o = ornekler(25);
    let mut duyulan: Vec<String> = o.iter().map(|x| x.metin.clone()).collect();
    duyulan[3] = "Skeç sekmesine tıkla.".into();
    duyulan[4] = "Layn aracını seç.".into();
    duyulan[7] = "Smart Daymenşın'a tıkla.".into();
    let iyi = |m: &str, adlar: &[String]| {
        assert!(!adlar.is_empty(), "ekran listesi olmayan cumle sorulmaz");
        m.replace("Skeç", "Sketch").replace("Layn", "Line").replace("Daymenşın", "Dimension")
    };
    let s = ekran_olc(&o, &duyulan, &iyi);
    assert_eq!(s, EkranSonucu { duzeltti: 3, bozdu: 0, bosuna: 0 });
    assert!(s.acilsin());
    let bozan = move |m: &str, a: &[String]| iyi(m, a).replace("Dosya", "Düzen");
    let s = ekran_olc(&o, &duyulan, &bozan);
    assert!(s.bozdu >= 1 && !s.acilsin(), "{s:?}");
    assert_eq!(ekran_olc(&o, &duyulan, &|m, _| m.into()), EkranSonucu::default());
    assert!(!EkranSonucu::default().acilsin());

    let k = klasor("ekran");
    let yol = k.join("ayarlar.json");
    std::fs::write(&yol, r#"{"kisayol":"f9","bilinmeyen":7}"#).unwrap();
    assert!(ekrana_gore_sec(&o, &duyulan, &bozan, &yol).unwrap().is_none());
    assert_eq!(Ayarlar::ham_alan(&yol, "ekrana_gore"), None);
    assert!(ekrana_gore_sec(&o, &duyulan, &iyi, &yol).unwrap().unwrap().contains("3 cümle"));
    assert_eq!(Ayarlar::ham_alan(&yol, "ekrana_gore"), Some(true.into()));
    assert_eq!(Ayarlar::ham_alan(&yol, "bilinmeyen"), Some(7.into()));
    // Zaten aciksa yinelenmez; sonradan kapatilan yeniden acilmaz.
    assert!(ekrana_gore_sec(&o, &duyulan, &iyi, &yol).unwrap().is_none());
    Ayarlar::alanlari_kaydet(&yol, &[("ekrana_gore", false.into())]).unwrap();
    assert!(ekrana_gore_sec(&o, &duyulan, &iyi, &yol).unwrap().is_none());
    assert_eq!(Ayarlar::ham_alan(&yol, "ekrana_gore"), Some(false.into()));
    std::fs::remove_dir_all(k).unwrap();
}

// --- kayit ---------------------------------------------------------------

/// Her dinlemede siradaki adim: ses ("ok"), kisa ses, sessizlik ya da kullanicinin istegi.
#[derive(Clone, Copy)]
enum Adim {
    Oku,
    Kisa,
    Sus,
    Iste(Istek),
    Dur,
}

fn yurut(dizin: &Path, adimlar: &[Adim]) -> (Bitis, Vec<String>) {
    let (sira, dur, istek) = (Cell::new(0), Cell::new(false), Mutex::new(None));
    let gosterilen = RefCell::new(Vec::new());
    let b = kaydet(dizin, &Sahne {
        goster: &|m| gosterilen.borrow_mut().push(m.to_string()),
        dinle: &|iptal| {
            let a = adimlar[sira.get()];
            sira.set(sira.get() + 1);
            match a {
                Adim::Oku => return Ok(Some(vec![0.5; 16_000 * 4])),
                Adim::Kisa => return Ok(Some(vec![0.5; 800])),
                Adim::Sus => {}
                Adim::Iste(i) => *istek.lock().unwrap() = Some(i),
                Adim::Dur => dur.set(true),
            }
            assert_eq!(iptal(), !matches!(a, Adim::Sus));
            Ok(None)
        },
        durdu: &|| dur.get(),
        istek: &istek,
    })
    .unwrap();
    assert_eq!(sira.get(), adimlar.len(), "butun adimlar kullanilmadi");
    (b, gosterilen.into_inner())
}

#[test]
fn yarim_kalan_kayit_kaldigi_yerden_surer() {
    use Adim::*;
    let k = klasor("kayit");
    let (b, g) = yurut(&k, &[Oku, Oku, Iste(Istek::Bitir)]);
    assert_eq!((b, ornek_sayisi(&k)), (Bitis::Istendi(Istek::Bitir), 2));
    assert_eq!(g[0], "Ses ayarı 1/25 · Şunu oku: “Not defterini aç.”");
    // Ikinci oturum ucuncu cumleden baslar; atlanan bir daha sorulmaz.
    let (b, g) = yurut(&k, &[Iste(Istek::Atla), Oku, Dur]);
    assert!(b == Bitis::Durduruldu && g[0].starts_with("Ses ayarı 3/25") && g[1].starts_with("Ses ayarı 4/25"), "{g:?}");
    let (b, g) = yurut(&k, &[Sus, Sus]);
    assert!(b == Bitis::Sustu && g[0].starts_with("Ses ayarı 5/25") && g[1].contains("Duyamadım. Şunu oku"), "{g:?}");
    assert_eq!(ornek_sayisi(&k), 3);
    // Metni yazilmamis (yarida kesilmis) ve cumlesi degismis kayit ornek sayilmaz.
    std::fs::remove_file(ornek_yolu(&k, 0, "txt")).unwrap();
    std::fs::write(ornek_yolu(&k, 1, "txt"), "eski cümle").unwrap();
    assert_eq!((ornek_sayisi(&k), siradaki(&k)), (1, Some(0)));
    let (b, _) = yurut(&k, &[Oku; 23]);
    assert_eq!((b, ornek_sayisi(&k)), (Bitis::Tamam, 24));
    std::fs::remove_dir_all(k).unwrap();
}

#[test]
fn tekrar_az_once_okunani_yeniler_kisa_kayit_bir_kez_geri_cevrilir() {
    use Adim::*;
    let k = klasor("tekrar");
    let (_, g) = yurut(&k, &[Iste(Istek::Tekrar), Oku, Iste(Istek::Tekrar), Oku, Iste(Istek::Tekrar), Iste(Istek::Atla), Kisa, Oku, Kisa, Kisa, Dur]);
    let no: Vec<&str> = g.iter().map(|m| m.split(['/', ' ']).nth(2).unwrap()).collect();
    // Basta tekrar edilecek bir sey yok; "tekrar"dan sonra "atla" eski kaydi silmez.
    assert_eq!(no, ["1", "1", "2", "1", "2", "1", "2", "2", "3", "3", "4"]);
    assert!(g[7].contains("Kısa geldi, bir daha. Şunu oku"), "{g:?}");
    assert_eq!(ornek_sayisi(&k), 3);
    assert!(kayit_kusuru(0, &vec![0.001; 48_000]).unwrap().contains("kısık"));
    std::fs::remove_dir_all(k).unwrap();
}

#[test]
fn wav_gidip_gelir_silme_yabanci_dosyaya_dokunmaz() {
    let pcm = [0.0, 0.5, -0.5, 1.0, -1.0, 2.0];
    let o = wav_oku(&wav_yaz(&pcm)).unwrap();
    assert!(o.iter().zip([0.0, 0.5, -0.5, 1.0, -1.0, 1.0]).all(|(a, b)| (a - b).abs() < 1e-3), "{o:?}");
    assert_eq!(wav_oku(b"RIFF"), None);
    let mut sekiz_bit = wav_yaz(&pcm);
    sekiz_bit[34] = 8;
    assert_eq!(wav_oku(&sekiz_bit), None);

    let k = klasor("sil");
    assert_eq!(ornekleri_sil(&k), "Kayıtlı ses örneğin yok.");
    std::fs::create_dir_all(&k).unwrap();
    ornek_kaydet(&k, 0, &pcm).unwrap();
    ornek_kaydet(&k, 11, &pcm).unwrap();
    atla(&k, 3).unwrap();
    let yabanci = ["05.2024 notlar.txt", "12.mp3", "atlanan.txt.bak", "benim.wav"];
    for ad in yabanci.iter().chain(&["07.wav.4120-3.tmp", "atlanan.txt.4120-4.tmp"]) {
        std::fs::write(k.join(ad), "x").unwrap();
    }
    assert!(ornekleri_sil(&k).starts_with("2 ses örneğin silindi"));
    let mut kalan: Vec<_> = std::fs::read_dir(&k).unwrap().flatten().map(|d| d.file_name()).collect();
    kalan.sort();
    assert_eq!(kalan, yabanci);
    std::fs::remove_dir_all(k).unwrap();
}

#[test]
fn olcum_ayari_yazar_oteki_alanlar_kalir() {
    let k = klasor("olc");
    let yol = k.join("ayarlar.json");
    std::fs::write(&yol, r#"{"kisayol":"f9"}"#).unwrap();
    let az = olc_ve_sec(&k, &yol, &|| true, &mut |_, _| unreachable!(), &|_| {}).unwrap();
    assert!(az.contains("en az 12"), "{az}");
    for i in 0..CUMLELER.len() {
        ornek_kaydet(&k, i, &sahte_ses(i)).unwrap();
    }
    let cevir = |yarayan: bool| {
        olc_ve_sec(&k, &yol, &|| true, &mut |a, pcm| {
            let i = sahte_sira(pcm);
            let bozuk = i % 3 == 0 && !(yarayan && a.ipucu == "terim") || i == 4;
            Ok(Cevrilen { metin: if bozuk { "zırt".into() } else { CUMLELER[i].metin.into() }, sozler: Vec::new() })
        }, &|_| {})
        .unwrap()
    };
    let m = cevir(false);
    assert!(m.starts_with("25 cümleden 15 tanesini doğru anladım.") && m.contains("ayarına dokunmadım"), "{m}");
    assert_eq!(std::fs::read_to_string(&yol).unwrap(), r#"{"kisayol":"f9"}"#);
    let m = cevir(true);
    assert!(m.starts_with("Sesine göre ayarladım: 25 cümleden 15 tanesi doğruydu, şimdi 24. Değişen: ipucu biçimi “terim”."), "{m}");
    assert!(m.contains("- “Line aracını seç.” → “zırt”"), "{m}");
    let a = Ayarlar::yoldan_yukle(&yol);
    assert_eq!((a.kisayol.as_deref(), a.ses_ayari), (Some("f9"), SesAyari { ipucu: "terim".into(), ..Default::default() }));
    std::fs::remove_dir_all(k).unwrap();
}

#[test]
fn eski_ayar_dosyasi_bugunku_sesi_verir() {
    let a: Ayarlar = serde_json::from_str(r#"{"saglayici":"claude"}"#).unwrap();
    assert_eq!(a.ses_ayari, SesAyari { model: None, isin: 3, gurultu: false, normalize: true, ipucu: "tam".into() });
    let a: Ayarlar = serde_json::from_str(r#"{"ses_ayari":{"isin":5}}"#).unwrap();
    assert_eq!((a.ses_ayari.isin, a.ses_ayari.normalize, a.ses_ayari.ipucu.as_str()), (5, true, "tam"));
}

// --- guven ---------------------------------------------------------------

#[test]
fn guven_duzeltilmis_kirpilmis_ve_birlesik_metinle_eslesir() {
    let c = |s: &[(&str, f32)]| Cevrilen {
        metin: s.iter().map(|x| x.0).collect::<Vec<_>>().join(" "),
        sozler: s.iter().map(|x| (x.0.to_string(), x.1)).collect(),
    };
    assert_eq!(guven("Hiç söylenmemiş cümlecik"), None);
    let m = duyuldu(c(&[("Ajan,", 0.3), ("mavi", 0.9), ("kutuyu", 0.6), ("aç.", 0.8)]));
    assert_eq!(guven(&m), Some(0.3));
    // Uyandirma sozcugu atildi; noktalama ve buyuk harf farki onemsiz.
    assert_eq!(guven("Mavi kutuyu aç"), Some(0.6));
    assert_eq!(guven("mavi kutuyu kapat"), None);
    assert_eq!(guven(""), None);
    // Sozluk iki sozcugu bir sozcuge cevirdi: ikisinin zayifi.
    let m = duyuldu(c(&[("solid", 0.9), ("works", 0.4), ("yeşil", 0.95), ("parça", 0.7)]));
    assert_eq!(m, "SolidWorks yeşil parça");
    assert_eq!(guven("SolidWorks yeşil parça"), Some(0.4));
    assert_eq!(guven("yeşil parça"), Some(0.7));
    // Yarim cumle ve devami ("Şunu yaz." + "…") iki ayri ceviridir.
    duyuldu(c(&[("Zeynep'e", 0.8), ("yaz.", 0.9)]));
    duyuldu(c(&[("Turuncu", 0.5), ("kedi.", 0.95)]));
    assert_eq!(guven("Zeynep'e yaz Turuncu kedi."), Some(0.5));
    // Ayni sozun son soylenisi gecerlidir.
    duyuldu(c(&[("Turuncu", 0.99), ("kedi.", 0.97)]));
    assert_eq!(guven("turuncu kedi"), Some(0.97));
    // Guven vermeyen DLL kayit birakmaz.
    assert_eq!(duyuldu(Cevrilen { metin: "Lacivert şemsiye".into(), sozler: vec![] }), "Lacivert şemsiye");
    assert_eq!(guven("Lacivert şemsiye"), None);
}

#[test]
fn guven_yinelenen_ve_degisen_sozcukte_kaymaz() {
    let ham = |s: &[(&str, f32)]| s.iter().map(|x| (x.0.to_string(), x.1)).collect::<Vec<_>>();
    let son = |s: &str| sade_sozler(s);
    let h = ham(&[("a", 0.9), ("b", 0.8), ("a", 0.2), ("b", 0.1)]);
    assert_eq!(guveni_tasi(&h, &son("a b")).len(), 2);
    assert_eq!(guveni_tasi(&ham(&[("x", 0.5), ("k", 0.9)]), &son("y z k")), [0.5, 0.5, 0.9]);
    assert_eq!(guveni_tasi(&ham(&[("k", 0.9), ("x", 0.5)]), &son("k y")), [0.9, 0.5]);
    assert_eq!(guveni_tasi(&[], &son("k")), [1.0]);
    assert!(guveni_tasi(&h, &[]).is_empty());
}

// --- sozler --------------------------------------------------------------

#[test]
fn konusma_diliyle_acilir() {
    for m in ["Sesimi ayarla.", "sesimi ayarlar mısın?", "Ajan, sesime göre ayarla", "kendini sesime göre ayarla lütfen", "Ses ayarı yap", "sesimi ayarlamaya devam et", "Sesimi ayarlı.", "Sesimi ayarlan."] {
        assert_eq!(crate::dogal::komut(m).as_deref(), Some("/ses-ayari"), "{m}");
    }
    assert_eq!(crate::dogal::komut("Ses örneklerimi sil").as_deref(), Some("/ses-ayari sil"));
    for m in [
        "sesi ayarla", "sesini ayarla", "sesimi ayarlamıştım", "sesi aç", "sesimi kapat", "ses ayarlarını aç", "sesimi duyuyor musun", "ses kayıtlarımı sil", "sesimi ayarla diye yaz",
        "örnekleri sil", "atla", "tekrar", "bitir", "mikrofonu ayarla", "sesimi 30 yap",
    ] {
        assert_eq!(cumle_durumla(m, false), None, "{m}");
    }
    for (m, k) in [("atla", "atla"), ("Tekrar.", "tekrar"), ("bir daha", "tekrar"), ("bitti", "bitir"), ("sesimi ayarla", "")] {
        assert_eq!(cumle_durumla(m, true), Some(k), "{m}");
    }
    for m in ["bu videoyu atla", "tekrar aç", "işi bitir", "chrome'u aç"] {
        assert_eq!(cumle_durumla(m, true), None, "{m}");
    }
    // Model bu isi kendiliginden baslatamaz.
    assert_eq!(crate::dogal::izin("/ses-ayari", "sesimi ayarla"), crate::dogal::Izin::Onay);
    assert_eq!(crate::dogal::izin("/ses-ayari sil", "x"), crate::dogal::Izin::Yok);
}

/// Gercek Whisper ile butun olcum; mikrofon ve hoparlor kullanilmaz.
/// AJAN_SES_ORNEK (uygulamanin 01.wav dizisi veya eski 00.wav dizisi) verilirse calisir; AJAN_SES_DLL; AJAN_SES_MODELLER: klasor.
/// AJAN_SES_BOZ="kazanc,gurultu" sesi kisar ve gurultu ekler.
#[test]
fn gercek_whisper_ile_olcum() {
    let Some(ses) = std::env::var_os("AJAN_SES_ORNEK").map(PathBuf::from) else { return };
    let al = |a: &str| PathBuf::from(std::env::var_os(a).unwrap_or_else(|| panic!("{a} gerekli")));
    let (dll, modeller) = (al("AJAN_SES_DLL"), al("AJAN_SES_MODELLER"));
    let boz = std::env::var("AJAN_SES_BOZ").unwrap_or_else(|_| "1,0".into());
    let (kazanc, gurultu) = boz.split_once(',').map(|(a, b)| (a.parse::<f32>().unwrap(), b.parse::<f32>().unwrap())).unwrap();
    let mut t = 7u32;
    let sifirdan = ses.join("00.wav").is_file();
    let ornekler: Vec<Ornek> = CUMLELER
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let yol = if sifirdan { ses.join(format!("{i:02}.wav")) } else { ornek_yolu(&ses, i, "wav") };
            let mut pcm = wav_oku(&std::fs::read(yol).unwrap()).unwrap();
            for x in &mut pcm {
                t = t.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                *x = *x * kazanc + ((t >> 8) as f32 / (1 << 23) as f32 - 1.0) * gurultu;
            }
            Ornek { metin: c.metin.into(), ekran: c.ekran.iter().map(|s| s.to_string()).collect(), pcm }
        })
        .collect();
    let mut yer: Option<Yazici> = None;
    let iptal = AtomicBool::new(false);
    let mut satir: Vec<(SesAyari, u128, u32)> = Vec::new();
    let mut guvenler: Vec<(f32, bool, String)> = Vec::new();
    let bas = Instant::now();
    let k = sec(&SesAyari::default(), &["ggml-large-v3-turbo-q5_0.bin".into()], &|| true, &ornekler, &mut |a, pcm| {
        let m = modeller.join(a.model.as_deref().unwrap_or(ses::yazi::MODEL));
        if yer.as_ref().is_none_or(|y| y.model() != m) {
            yer = None;
            yer = Some(Yazici::yukle(&dll, &m)?);
        }
        let t = Instant::now();
        let c = a.cevir(yer.as_mut().unwrap(), pcm, &iptal)?;
        let ms = t.elapsed().as_millis();
        let i = ornekler.iter().position(|o| o.pcm == pcm).unwrap();
        let metin = duyuldu(c.clone());
        assert_eq!(c.sozler.len(), c.metin.split_whitespace().filter(|w| w.chars().any(char::is_alphanumeric)).count(), "{c:?}");
        let h = sozcuk_hatasi(&sozcukler(&ornekler[i].metin), &sozcukler(&metin));
        if *a == SesAyari::default() {
            guvenler.push((guven(&metin).unwrap_or(-1.0), anlam(&metin) == anlam(&ornekler[i].metin), metin.clone()));
        }
        match satir.last_mut() {
            Some(s) if s.0 == *a => (s.1, s.2) = (s.1 + ms, s.2 + h),
            _ => satir.push((a.clone(), 0, 0)),
        }
        Ok(metin)
    }, &|_, _| {})
    .unwrap();
    for (a, ms, h) in satir {
        println!("{:>4} ms/cümle  {h:>3} sözcük hatası  {a:?}", ms / ornekler.len() as u128);
    }
    guvenler.remove(0);
    guvenler.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (g, d, m) in guvenler {
        println!("{g:.2} {} {m}", if d { "doğru " } else { "YANLIŞ" });
    }
    println!("{:.0} sn\n{}", bas.elapsed().as_secs_f32(), sonuc_metni(&k, &SesAyari::default(), &ornekler));
}
