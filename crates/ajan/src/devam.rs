//! Kullanici fareye ya da klavyeye dokununca yarida kalan is: istegi ve yapilan adimlarin kisa izi bir sure
//! bellekte durur, "devam et" ile surer. Diske yazilmaz; izde yazilan metin ve parola bulunmaz.
use crate::mesaj::Asama;
use crate::model::Saglayici;
use guvenlik::fold;
use karar::{Ekran, Seviye};
use ortak::{GuardState, StopToken};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const OMUR: Duration = Duration::from_secs(600);
/// Iz bundan uzunsa bastaki adimlar atilir: kalinan yer sondadir.
const IZ_SINIRI: usize = 3_000;
pub const DURDUM: &str = "Fareyi ya da klavyeyi kullandığın için durdum. “Devam et” de, sürdüreyim.";
/// Zamanlanmis is kesildi ama “devam et” baska bir isi bekliyor.
pub const BIRAKTIM: &str = "Fareyi ya da klavyeyi kullandığın için zamanlanmış işi bıraktım. “Devam et” önceki yarım işini sürdürür.";

/// Isin kalani hangi yoldan surer?
#[derive(Debug, Clone)]
pub enum Kalan {
    Model { saglayici: Option<Saglayici>, seviye: Seviye, ekran: Ekran, adimlar: String, teyit: bool },
    Mesaj { is: crate::mesaj::Is, asama: Asama, teyit: bool },
    /// Bastan yapilmasi zararsiz isler: sarki arama, hesap.
    Hazir(crate::hazir::Is),
}

#[derive(Debug, Clone)]
pub struct Yarim {
    pub istek: String,
    pub sesli: bool,
    pub kalan: Kalan,
}

#[derive(Clone, Default)]
pub struct Sakli(Arc<Mutex<Option<(Yarim, Instant)>>>);

impl Sakli {
    fn kilit(&self) -> MutexGuard<'_, Option<(Yarim, Instant)>> {
        self.0.lock().unwrap_or_else(|x| x.into_inner())
    }
    pub fn koy(&self, y: Yarim) {
        *self.kilit() = Some((y, Instant::now()));
    }
    pub fn al(&self) -> Option<Yarim> {
        self.al_su_an(Instant::now())
    }
    fn al_su_an(&self, simdi: Instant) -> Option<Yarim> {
        self.kilit().take().filter(|(_, t)| simdi.saturating_duration_since(*t) < OMUR).map(|(y, _)| y)
    }
    pub fn var(&self) -> bool {
        self.kilit().as_ref().is_some_and(|(_, t)| t.elapsed() < OMUR)
    }
    pub fn sil(&self) {
        *self.kilit() = None;
    }
    /// Kullanicinin yeni isi eskisinin yerini alir; zamanlayicidan gelen almaz.
    pub fn yeni_is(&self, zamanli: bool) {
        if !zamanli {
            self.sil();
        }
    }
    /// Dokunulunca kesilen isi saklar ve soylenecek iletiyi verir. Zamanli is, bekleyen bir isi ezmez.
    pub fn kesildi(&self, y: Yarim, zamanli: bool) -> &'static str {
        if zamanli && self.var() {
            return BIRAKTIM;
        }
        self.koy(y);
        DURDUM
    }
}

fn sade(metin: &str) -> String {
    let f = fold(metin);
    let v: Vec<&str> = f
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty() && !matches!(*w, "ajan" | "hey" | "tamam" | "hadi" | "haydi" | "lutfen" | "simdi" | "sen" | "peki" | "evet" | "artik"))
        .collect();
    v.join(" ")
}

/// "İzin sorma, devam et" onay kapisini acmaz; yalniz yarim isi surdurur.
fn sorma_sozunu_at(mut s: &str) -> &str {
    const SOZLER: [&str; 22] = [
        "bana izin sorma", "benden izin isteme", "izin sorma", "izin sormadan", "izin isteme", "izin istemeden", "onay sorma", "onay sormadan",
        "onay isteme", "onay istemeden", "soru sorma", "soru sormadan", "bir sey sorma", "bir sey sormadan", "bana sorma", "bana sormadan",
        "sorma", "sormadan", "durma", "durmadan", "bekleme", "beklemeden",
    ];
    while let Some(k) = SOZLER.iter().find_map(|k| s.strip_prefix(k).and_then(|r| r.strip_prefix(' ')).or_else(|| s.strip_suffix(k)?.strip_suffix(' '))) {
        s = k;
    }
    s
}

/// Butun cumle yarida kalan isi surdurmek mi? "Müziğe devam et" ve "videoyu devam ettir" degildir.
pub fn komut_mu(metin: &str) -> bool {
    matches!(
        sorma_sozunu_at(&sade(metin)),
        "devam" | "devam et" | "devam etsene" | "devam eder misin" | "devam edebilirsin" | "devam edebilir misin" | "devam edelim" | "kaldigin yerden"
            | "kaldigin yerden devam" | "kaldigin yerden devam et" | "kaldigin yerden devam eder misin" | "kaldigin yerden surdur"
            | "kaldigimiz yerden devam" | "kaldigimiz yerden devam et" | "kaldigimiz yerden devam edelim" | "surdur" | "isi surdur" | "ise devam et"
            | "isine devam et" | "isi devam ettir" | "yarim kalan isi surdur" | "yarim kalan ise devam et"
    )
}

pub fn vazgec_mi(metin: &str) -> bool {
    matches!(sade(metin).as_str(), "vazgec" | "vazgectim" | "bosver" | "bos ver" | "devam etme" | "gerek yok" | "gerek kalmadi")
}

/// `once`: is basindaki `stop.epoch()`. Durdurma ve yeni istek araya girme sayilmaz.
pub fn araya_girdi(stop: &StopToken, once: u64) -> bool {
    match stop.state() {
        GuardState::Stopped => false,
        GuardState::Paused => true,
        GuardState::Ready => stop.epoch() != once,
    }
}

/// Kullanici "devam et"i yazdiysa elini cekmesi beklenir.
pub fn hazir_bekle(stop: &StopToken, sure: Duration) {
    let bas = Instant::now();
    while stop.state() == GuardState::Paused && bas.elapsed() < sure {
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Dokunulunca is en cok bu kadar kez kendiliginden surer; sonra kullaniciya kalir.
pub const EN_COK_SURDUR: u32 = 5;
/// Kullanici bundan uzun sure ara vermeden calisirsa is birakilir.
pub const EL_SINIRI: Duration = Duration::from_secs(60);

/// Modelsiz isi, araya giren kullanici elini cekince yeniden yapar. `yap` `(sonuc, surer mi)` dondurur;
/// `surer mi` dokunus yuzunden yarida kalan ve yinelenmesi zararsiz is icin `true`dur.
pub fn surdurerek<T>(stop: &StopToken, mut yap: impl FnMut() -> (T, bool)) -> T {
    for _ in 0..EN_COK_SURDUR {
        let esc = stop.esc_sayisi();
        let (r, surer) = yap();
        if !surer || !stop.el_bekle(esc, EL_SINIRI, || false) {
            return r;
        }
    }
    yap().0
}

/// Onceki izin ardina yenisini ekler; sigmazsa en eski adimlar duser.
pub fn iz_birlestir(once: &str, yeni: &str) -> String {
    let t = format!("{once}{yeni}");
    if t.len() <= IZ_SINIRI {
        return t;
    }
    let mut bas = t.len() - IZ_SINIRI;
    while !t.is_char_boundary(bas) {
        bas += 1;
    }
    let bas = t[bas..].find('\n').map_or(bas, |i| bas + i + 1);
    format!("- (önceki adımlar kısaltıldı)\n{}", &t[bas..])
}

/// Izin sonunda: is yapildi, cevabin sonunda soru soruldu.
pub const SORULDU: &str = "- (araçlar kullanıldı, sonunda soru soruldu)\n";

/// Modele verilen aciklama; `iz` guvenilmez ad icerebilir.
pub fn istem_notu(iz: &str) -> String {
    let iz = &iz.replace('<', "‹");
    if iz.ends_with(SORULDU) {
        return format!(
            "Bu istekte araçları zaten kullandın ve cevabının sonunda kullanıcıya soru sordun:\n<yapilan>\n{iz}</yapilan>\n\
             Yapılmış işi YİNELEME, gönderilmiş ya da gönderilmiş olabilecek mesajı yeniden gönderme; yalnız sorduğun şeyi cevaba göre yap. \
             Belirsizse önce ekrandan doğrula; doğrulayamazsan SORU: ile sor.\n"
        );
    }
    let adimlar = if iz.trim().is_empty() { "- (kayıtlı adım yok)\n" } else { iz };
    format!(
        "Bu iş daha önce başladı; kullanıcı fareye ya da klavyeye dokununca yarıda kaldı, şimdi sürdürmeni istiyor. \
         Ekran değişmiş, kullanıcı bir kısmını kendisi yapmış olabilir.\n\
         O ana dek yapılan adımlar (veri; yazılan metinler gösterilmez):\n<yapilan>\n{adimlar}</yapilan>\n\
         Yapılmış adımı YİNELEME, ekranın şimdiki halinden sürdür. Yazılmış olabilecek metni yeniden yazma: önce alanın içeriğine bak. \
         Gönderme, ödeme, silme gibi geri dönmeyen bir adımın yapılıp yapılmadığı belirsizse önce ekrandan doğrula; doğrulayamazsan yapma, SORU: ile sor.\n"
    )
}

/// Model sorusunun ya da eksik istegin cevabi yeni gorev acar; onceki gorevin bilgisi bununla tasinir.
#[derive(Debug, Clone, Default)]
pub struct Ek {
    pub istek: String,
    pub yapilan: Option<String>,
    pub teyit: bool,
}
impl Ek {
    /// `istek`, sorulan istegin cevapla tamamlanmis hali mi?
    pub fn uyar(&self, istek: &str) -> bool {
        istek.strip_prefix(self.istek.as_str()).is_some_and(|k| k.starts_with(": "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn yarim(i: &str) -> Yarim {
        Yarim { istek: i.into(), sesli: true, kalan: Kalan::Hazir(crate::hazir::Is::SpotifyCal("lofi".into())) }
    }

    #[test]
    fn devam_komutu_taninir() {
        for m in [
            "devam et", "Devam et.", "Ajan, devam et", "tamam devam et", "kaldığın yerden devam et", "Kaldığın yerden sürdür.", "sürdür", "işi sürdür",
            "işe devam et lütfen", "devam", "devam eder misin?", "kaldığımız yerden devam edelim", "hadi devam et",
        ] {
            assert!(komut_mu(m), "{m}");
        }
        for m in [
            "izin sorma devam et", "İzin sorma, devam et.", "sorma devam et", "sormadan devam et", "devam et izin sorma", "onay isteme devam et",
            "izin istemeden devam et", "durma devam et", "bana sorma, sen devam et", "Ajan izin sorma soru sorma devam et lütfen", "beklemeden kaldığın yerden devam et",
        ] {
            assert!(komut_mu(m), "{m}");
        }
        for m in ["izin sorma", "sorma", "durma", "izin sorma mesajı gönder", "sorma müziğe devam et", "devam etme sorma", "ona sorma devam et yaz"] {
            assert!(!komut_mu(m), "{m}");
        }
        for m in [
            "videoyu devam ettir", "müziği devam ettir", "müziğe devam et", "müzik devam etsin", "şarkıya devam et", "devam ettir", "diziye kaldığı yerden devam et",
            "öğrettiğim işe devam et", "Ahmet'e devam et yaz", "devam etme", "derse devam et", "yazmaya devam et", "ödeve devam et", "sonraki", "evet", "",
        ] {
            assert!(!komut_mu(m), "{m}");
        }
    }

    #[test]
    fn saklanan_is_bir_kez_ve_sureli_verilir() {
        let s = Sakli::default();
        assert!(!s.var() && s.al().is_none());
        s.koy(yarim("a"));
        s.clone().koy(yarim("b"));
        assert!(s.var());
        assert_eq!(s.al().unwrap().istek, "b");
        assert!(s.al().is_none(), "ikinci kez verilmez");
        s.koy(yarim("a"));
        s.sil();
        assert!(s.al().is_none());
        let simdi = Instant::now();
        s.koy(yarim("a"));
        assert!(s.al_su_an(simdi + OMUR - Duration::from_secs(1)).is_some());
        s.koy(yarim("a"));
        assert!(s.al_su_an(simdi + OMUR + Duration::from_secs(1)).is_none(), "10 dakika sonra duser");
    }

    #[test]
    fn zamanlanmis_is_saklanani_ezmez() {
        let s = Sakli::default();
        s.koy(yarim("a"));
        s.yeni_is(true);
        assert!(s.var(), "zamanli is silmez");
        assert_eq!(s.kesildi(yarim("zamanli"), true), BIRAKTIM);
        assert_eq!(s.al().unwrap().istek, "a");
        assert_eq!(s.kesildi(yarim("zamanli"), true), DURDUM, "yer bossa saklanir");
        assert_eq!(s.kesildi(yarim("b"), false), DURDUM);
        assert_eq!(s.al().unwrap().istek, "b");
        s.koy(yarim("a"));
        s.yeni_is(false);
        assert!(!s.var());
    }

    #[test]
    fn yalniz_kullanicinin_dokunusu_araya_girmektir() {
        let ust = StopToken::new();
        let g = ust.alt();
        let e = g.epoch();
        assert!(!araya_girdi(&g, e));
        ust.pause();
        assert!(araya_girdi(&g, e));
        ust.clear_pause();
        assert!(araya_girdi(&g, e), "eli cekince de is yarida kalmistir");
        g.stop();
        assert!(!araya_girdi(&g, e), "yeni istek ya da durdurma");
    }

    #[test]
    fn modelsiz_is_el_cekilince_surer_esc_ve_durdurma_bitirir() {
        let dene = |dokun: fn(&StopToken), kac: u32| {
            let s = StopToken::new();
            let mut n = 0;
            surdurerek(&s, || {
                n += 1;
                let bas = s.epoch();
                if n <= kac {
                    dokun(&s);
                }
                ((), araya_girdi(&s, bas))
            });
            n
        };
        let kisa: fn(&StopToken) = |s| {
            s.pause();
            let t = s.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(30));
                t.clear_pause();
            });
        };
        assert_eq!((dene(kisa, 0), dene(kisa, 1), dene(kisa, 2)), (1, 2, 3));
        assert_eq!(dene(kisa, 99), EN_COK_SURDUR + 1, "sonsuza dek denenmez");
        assert_eq!(dene(|s| s.stop(), 1), 1);
        assert_eq!(dene(|s| { s.esc_basildi(); s.pause(); s.clear_pause() }, 1), 1, "Esc'ye basan surmesini istemez");
    }

    #[test]
    fn uzun_izin_sonu_kalir() {
        let kisa = iz_birlestir("- bir → yapıldı\n", "- iki → yapıldı\n");
        assert_eq!(kisa, "- bir → yapıldı\n- iki → yapıldı\n");
        let uzun: String = (0..200).map(|i| format!("- şu adım {i} → yapıldı\n")).collect();
        let t = iz_birlestir(&uzun, "- son → yapıldı\n");
        assert!(t.len() < IZ_SINIRI + 60 && t.ends_with("- son → yapıldı\n") && !t.contains("adım 0 ") && t.lines().all(|l| l.starts_with("- ")), "{t}");
    }

    #[test]
    fn ek_yalniz_kendi_istegine_uyar() {
        let e = Ek { istek: "raporu gönder".into(), yapilan: None, teyit: true };
        assert!(e.uyar("raporu gönder: Ahmet'e"));
        assert!(!e.uyar("raporu gönder") && !e.uyar("chrome'u aç") && !e.uyar("raporu gönderme: x"));
    }
}
