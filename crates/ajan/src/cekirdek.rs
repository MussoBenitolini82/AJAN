//! Parcalarin birlestigi yer: motor, nobetci, arayuz ve cubuktan gelen komutlar.
use crate::acilir::acilir_mi;
use crate::ayarlar::Ayarlar;
use crate::devam::{self, Kalan, Sakli, Yarim};
use crate::mesaj::{emin, Asama};
use crate::model::{self, Gorev, Saglayici, Son};
use crate::sesli::Ses;
use crate::soru::AcikSoru;
use arayuz::{Status, Ui, UiConfig, UiEvent, UiParts};
use giris::{GdiScreen, Guard, InputConfig, SendInputDevice};
use guvenlik::fold;
use karar::{karar_ver, Karar, Seviye};
use komut::{Parsed, Parser, Workflows};
use motor::{ActOptions, Config, Engine, ObserveOptions, Parts, StepStatus};
use ogeler::{UiaElements, WinDesktop};
use ortak::*;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};

pub struct Secenek {
    pub mode: Mode,
    pub only_app: Option<String>,
}

pub struct Cekirdek {
    pub engine: Arc<Engine>,
    pub ui: Ui,
    /// Tepsiden "Cikis" secilince haber verir.
    pub cikis: Receiver<()>,
    stop: StopToken,
    ses: Arc<Ses>,
    mesgul: Arc<AtomicBool>,
    isler: Sender<(String, bool)>,
    havuz: Arc<model::Havuz>,
    _hatirlatici: crate::hatirlat::Hatirlatici,
    _zamanlayici: Option<crate::zamanla::Zamanlayici>,
    _pano_izleyici: crate::panolar::PanoIzleyici,
    _dosya_izleyici: crate::hafiza::DosyaIzleyici,
    _guard: Arc<Guard>,
}
impl Cekirdek {
    /// Hem hizli (Sonnet) hem guclu (Opus) Claude oturumlarini ve Whisper modelini onceden isitir.
    /// Yerel model ayarlara ve GPU yukune gore arka planda hazirlanir.
    pub fn isit(&self) {
        let (e1, h1) = (self.engine.clone(), self.havuz.clone());
        let _ = baslat("isit-kolay", move || h1.isit(&e1, Seviye::Kolay));
        let (e2, h2) = (self.engine.clone(), self.havuz.clone());
        let _ = baslat("isit-zor", move || {
            std::thread::sleep(Duration::from_millis(600));
            h2.isit(&e2, Seviye::Zor);
        });
        let s = self.ses.clone();
        let _ = baslat("isit-ses", move || s.onceden_yukle());
        let _ = baslat("ollama-sunucu", move || {
            let ayar = Ayarlar::yukle();
            if ayar.hibrit_yerel || ayar.saglayici.eq_ignore_ascii_case("ollama") || ayar.saglayici.eq_ignore_ascii_case("hibrit") {
                crate::api::ollama_baslat_gerekirse(&ayar);
                crate::dinamik::izle(ayar);
            }
        });
        let _ = baslat("temizlik", crate::temizlik::baslangic_temizligi);
        let (e, ui) = (Arc::downgrade(&self.engine), self.ui.clone());
        let _ = baslat("sabah", move || sabah_bekle(&e, &ui));
        if !cfg!(test) && crate::kilit::masaustu_mu() {
            let (ui, stop) = (self.ui.clone(), self.stop.clone());
            let _ = baslat("ilk-izin", move || ilk_izin_iste(&ui, &stop));
        }
    }

    /// API'siz eller serbest surekli dinleme (sohbet) modunu baslatir.
    pub fn sohbet_baslat(&self) {
        self.ses.sohbet_baslat(&self.ui, &self.stop, &self.mesgul, &self.isler);
    }
}
impl Drop for Cekirdek {
    fn drop(&mut self) {
        crate::canli::kapat();
        self.ses.sohbet_kapat(&self.ui);
        // Suren is model oturumunun kilidini tutar; durmazsa cikis onu bekler.
        self.stop.stop();
        self.havuz.bitir();
        self.engine.release();
        if let Some(t) = self.engine.tarayici() {
            t.kapat();
        }
        self.ui.shutdown();
    }
}

fn veri_klasoru() -> Option<PathBuf> {
    crate::veri_klasoru_yolu().map(|d| d.join("Ajan"))
}

pub fn kur(s: Secenek) -> Result<Cekirdek> {
    let ayar = Ayarlar::yukle();
    let stop = StopToken::new();
    let guard = Arc::new(Guard::start(stop.clone())?);
    let (is_tx, is_rx) = mpsc::channel::<(String, bool)>();
    let ses = Arc::new(Ses::new());
    let havuz = Arc::new(model::Havuz::default());
    let mesgul = Arc::new(AtomicBool::new(false));
    let (cik_tx, cikis) = mpsc::channel();
    let motor_yeri: Arc<OnceLock<(Weak<Engine>, Ui)>> = Arc::default();

    let yer = motor_yeri.clone();
    let olay_stop = stop.clone();
    let olay_ses = ses.clone();
    let olay_mesgul = mesgul.clone();
    let olay_isler = is_tx.clone();
    let ui = Ui::start_with(
        UiParts {
            stop: stop.clone(),
            physical: guard.physical(),
            on_event: Box::new(move |o| olay(o, &yer, &olay_stop, &olay_ses, &olay_mesgul, &olay_isler, &cik_tx)),
        },
        {
            // Kisa omurlu komutlar ve MCP sunucusu eski cubukla calisir; sag Ctrl tek surecindir.
            let ada = crate::kilit::masaustu_mu();
            UiConfig { mode: s.mode, ada: ada && ayar.gorunum != "cubuk", ada_cam: ayar.gorunum == "cam", ada_hap: ayar.ada_hap, cam_kenar: ayar.cam_kenar, yuz: ayar.yuz, imlec_yuzde: arayuz::imlec_yuzdesi(&ayar.imlec_hizi), konusma: ses::konus::konusma_duzeyi, sag_ctrl: ada, ..UiConfig::default() }
        },
    )?;

    if let Some(ref k) = ayar.kisayol {
        ui.set_hotkey(Some(k));
        std::thread::sleep(Duration::from_millis(50));
    }
    if ui.hotkey_error().is_some() {
        // AltGr birlesimleri (Ctrl+Alt+harf) Turkce klavyede harf yazar; o yuzden secilmez.
        ui.set_hotkey(Some("ctrl+shift+space"));
        std::thread::sleep(Duration::from_millis(50));
    }

    let tarayici = Arc::new(crate::tarayici::AjanTarayici::varsayilan());
    let nobet = guard.clone();
    let gosterge = ui.clone();
    let cizim_ui = ui.clone();
    let bak_ui = ui.clone();
    let bak: crate::bakis::Haber = Arc::new(move |yer, goruntu| bak_ui.ekrana_bak(yer, goruntu));
    let engine = Arc::new(
        Engine::new(
            Parts {
                screen: Arc::new(crate::bakis::Ekran(GdiScreen, bak.clone())),
                input: Arc::new(SendInputDevice::new(yazma_ayari())),
                elements: Arc::new(crate::bakis::Ogeler(UiaElements::new(), bak)),
                desktop: Arc::new(WinDesktop::new()),
                confirm: Arc::new(Onay(ui.clone())),
                risk: Arc::new(|a: &Action, c: &RiskContext| guvenlik::assess(a, c)),
                stop: stop.clone(),
                active: Arc::new(move |acik| nobet.set_active(acik && !crate::dikte::yaziyor())),
            },
            Config {
                mode: s.mode,
                only_app: s.only_app,
                max_edge: 1280,
                confirm_timeout: Duration::from_secs(60),
                log_path: if ayar.gunluk_acik { veri_klasoru().map(|d| d.join("sure.jsonl")) } else { None },
            },
        )
        .with_popups(Arc::new(acilir_mi))
        .with_siradan(Arc::new(guvenlik::siradan))
        .with_tarayici(tarayici)
        .with_pointer(Arc::new(move |adim| match adim {
            Some(c) if c.hold => gosterge.show_step(c.rect, &adim_etiketi(&c), c.click),
            Some(c) => c.rect.map_or(Duration::ZERO, |r| gosterge.show_target(r, &adim_etiketi(&c))),
            None => {
                gosterge.end_step();
                Duration::ZERO
            }
        }))
        .with_overlay(Arc::new(move |sekiller| match sekiller {
            Some(s) => cizim_ui.draw(s.into_iter().map(sekil_cevir).collect()),
            None => cizim_ui.clear(),
        })),
    );
    let _ = motor_yeri.set((Arc::downgrade(&engine), ui.clone()));

    let (he, hs, hm) = (Arc::downgrade(&engine), stop.clone(), mesgul.clone());
    ses.hazirligi_bagla(move |m, gecerli| {
        let Some(ad) = crate::aninda::konusurken_acilacak(m) else { return false };
        let (e, s, is) = (he.clone(), hs.clone(), hm.clone());
        // Pencere listesi ve acma, yaziya cevirmeyi bekletmesin.
        let devir = s.epoch();
        baslat("konusurken-ac", move || {
            konusurken_ac(&e, &s, &is, ad, || gecerli.upgrade().is_some() && s.epoch() == devir)
        }).is_ok()
    });

    let agiz = ses.agiz.clone();
    ui.duyuru_bagla(move |m, soylendi| agiz.duyuru(m, soylendi));

    let sakli = Sakli::default();
    let dm = mesgul.clone();
    let (e, u, st, sd, hv, sk) = (Arc::downgrade(&engine), ui.clone(), stop.clone(), ses.clone(), havuz.clone(), sakli.clone());
    baslat("durum", move || durum_izle(&e, &u, &st, &sd, &hv, &sk, &dm))?;
    let (e, u, st, hv, ms) =
        (Arc::downgrade(&engine), ui.clone(), stop.clone(), havuz.clone(), mesgul.clone());
    let (secilen, kulak) = (is_tx.clone(), ses.clone());
    ses.mesgulu_bagla(mesgul.clone());
    baslat("cubuk", move || {
        let mut c = Cubuk::new(u, st, ms, hv, secilen);
        c.ses = Some(kulak);
        c.sakli = sakli;
        for (metin, sesli) in is_rx {
            let Some(e) = e.upgrade() else { return };
            // Yeni istek onceki cevabin okunmasini keser; zamanli is kesmez.
            let zamanli = metin.starts_with(ZAMANLI);
            if let Some(a) = c.ses.as_ref().map(|s| s.agiz.clone()) {
                if !zamanli {
                    a.yeni_tur();
                }
                // Istegin arka planda suren isleri de bu tutamaci kopyalar.
                c.ui = c.ui.istek_icin(a.istek_basladi(sesli, zamanli));
            }
            // Tek istekteki hata cubugu butun oturum boyunca sagir birakmasin.
            let is = std::panic::AssertUnwindSafe(|| c.yap_secenekle(&e, &metin, sesli));
            let mut cevap = std::panic::catch_unwind(is)
                .unwrap_or_else(|_| "Bu istekte beklenmedik bir hata oldu; Ajan çalışmaya devam ediyor.".into());
            if let Some(s) = c.yeni_ayar_sorunu() {
                cevap = if cevap.is_empty() { s } else { format!("{s}\n\n{cevap}") };
            }
            // Arka plana gecen is durumunu kendi yazdi; bos bildirim onu siler ve cubugu acar.
            // Is modele gittiyse sonucu gorev bildirir; cubuk simdi acilirsa tiklamalarin onune gecer.
            if cevap.is_empty() {
                continue;
            }
            if c.mesgul.load(Ordering::SeqCst) {
                c.ui.say(&cevap);
            } else {
                c.ui.notify(&cevap);
            }
        }
    })?;
    let hatirlat_ui = ui.clone();
    let _hatirlatici = crate::hatirlat::Hatirlatici::baslat(Arc::new(move |msj| {
        hatirlat_ui.notify(msj);
    }));
    // Tek komutluk surecler zamanlanmis isi ustlenip yarida birakmasin.
    let _zamanlayici = crate::kilit::masaustu_mu().then(|| {
        let gonder = Mutex::new(is_tx.clone());
        crate::zamanla::Zamanlayici::baslat(Arc::new(move |is| {
            let _ = kilit(&gonder).send((format!("{ZAMANLI} {}", is.komut), false));
        }))
    });
    let _pano_izleyici = crate::panolar::PanoIzleyici::baslat();
    let _dosya_izleyici = crate::hafiza::DosyaIzleyici::baslat(ayar.clone());
    Ok(Cekirdek { engine, ui, cikis, stop, ses, mesgul, isler: is_tx, havuz, _hatirlatici, _zamanlayici, _pano_izleyici, _dosya_izleyici, _guard: guard })
}

const ILK_IZIN_METNI: &str = "Ajan tıklama, yazma, kısayol, pencere kapatma, uygulama ve site açma, dosya açıp taşıma ve istediğin mesajı gönderme gibi olağan işleri onay sormadan yapabilir.\n\nBanka ve ödeme ekranları, satın alma, silme, kaldırma, kurulum, bilgisayarı değiştiren terminal komutları ve emin olunamayan işler her seferinde yine sorulur. Parola alanları ve yönetici pencereleri korumalı kalır. İstediğin an 2 kez Esc veya 'dur' komutuyla durdurabilirsin; fareyi ya da klavyeyi kullanırsan Ajan elini çekmeni bekler. Bu tercihi /ayarlar panelinden değiştirebilirsin.\n\nAjan'ın onay sormadan çalışmasına izin veriyor musun?";

/// `Some(true)`: otomatik izin, `Some(false)`: acil durdurma nedeniyle ret, `None`: kullaniciya sor.
fn izin_karari(r: &ConfirmRequest, onaysiz: bool, stop: &StopToken) -> Option<bool> {
    if stop.state() != GuardState::Ready {
        return Some(false);
    }
    if onaysiz && r.siradan {
        return Some(true);
    }
    None
}

/// Acik ilk izin karti. Asil bir onay gelince kapanir: ayni anda tek kart gosterilebilir.
static ILK_KART: Mutex<Option<StopToken>> = Mutex::new(None);

fn izin_iste(ui: &Ui, r: &ConfirmRequest, stop: &StopToken, sure: Duration) -> bool {
    if let Some(karar) = izin_karari(r, crate::dikte::yaziyor() || Ayarlar::yukle().onaysiz_calis, stop) {
        if karar {
            eprintln!("onay yaniti: otomatik izin");
        }
        return karar;
    }
    let kart = kilit(&ILK_KART).clone();
    if let Some(k) = kart {
        k.stop();
        let bas = Instant::now();
        while kilit(&ILK_KART).is_some() && bas.elapsed() < Duration::from_secs(2) {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    let evet = ui.ask(r, stop, sure);
    eprintln!("onay yaniti: {}", if evet { "izin" } else { "ret" });
    evet
}

fn ilk_izin_iste(ui: &Ui, stop: &StopToken) {
    let ayar = Ayarlar::yukle();
    if ayar.ilk_izin_soruldu || ayar.onaysiz_calis {
        return;
    }
    std::thread::sleep(Duration::from_millis(1500));
    if stop.state() != GuardState::Ready {
        return;
    }
    const SURE: Duration = Duration::from_secs(300);
    let r = ConfirmRequest {
        title: "Ajan — İlk Kullanım İzni".into(),
        detail: ILK_IZIN_METNI.into(),
        needs_click: true,
        siradan: false,
    };
    let bas = Instant::now();
    let kart = stop.alt();
    *kilit(&ILK_KART) = Some(kart.clone());
    let evet = ui.ask(&r, &kart, SURE);
    *kilit(&ILK_KART) = None;
    // Baska kart acikken ya da pencere acilamayinca `ask` hemen false doner: bu kullanicinin yaniti degildir.
    let yanitsiz = !evet && !(Duration::from_millis(500)..Duration::from_secs(295)).contains(&bas.elapsed());
    if stop.state() != GuardState::Ready || kart.state() != GuardState::Ready || yanitsiz {
        return;
    }
    // Kart beklerken ayarlar sayfasindan secildiyse o gecerlidir.
    let simdi = Ayarlar::yukle();
    if simdi.ilk_izin_soruldu || simdi.onaysiz_calis {
        return;
    }
    let _ = Ayarlar::izin_kaydet(evet);
    if evet {
        ui.say("İzin kaydedildi; sıradan işlemlerde tekrar onay sorulmayacak (/ayarlar'dan değiştirebilirsin).");
    } else {
        ui.say("Tercihin kaydedildi; riskli işlemlerde onay sorulmaya devam edecek (/ayarlar'dan değiştirebilirsin).");
    }
}

/// Is panikle de bitse calisir.
struct Bitince<F: Fn()>(F);
impl<F: Fn()> Drop for Bitince<F> {
    fn drop(&mut self) {
        (self.0)()
    }
}

/// Yaniti stderr'e yazar; icerik yazilmaz.
struct Onay(Ui);
impl Confirm for Onay {
    fn ask(&self, r: &ConfirmRequest, s: &StopToken, t: Duration) -> bool {
        izin_iste(&self.0, r, s, t)
    }
}

/// Yazma hizi denemeleri icin: AJAN_YAZMA="tus|karakter,ms".
fn yazma_ayari() -> InputConfig {
    let mut c = InputConfig::default();
    if let Some((tur, ms)) = std::env::var("AJAN_YAZMA").ok().as_deref().and_then(|s| s.split_once(',')) {
        if let Ok(ms) = ms.parse::<u64>() {
            c.char_gap = Duration::from_millis(ms);
            c.real_keys = tur == "tus";
            if !c.real_keys {
                c.packet_gap = Duration::ZERO;
            }
        }
    }
    c
}

fn baslat(ad: &str, f: impl FnOnce() + Send + 'static) -> Result<()> {
    std::thread::Builder::new().name(ad.into()).spawn(f).map(drop).map_err(|e| Error::Os(e.to_string()))
}

fn olay(
    o: UiEvent,
    yer: &OnceLock<(Weak<Engine>, Ui)>,
    stop: &StopToken,
    ses: &Arc<Ses>,
    mesgul: &Arc<AtomicBool>,
    isler: &Sender<(String, bool)>,
    cikis: &Sender<()>,
) {
    let Some((engine, ui)) = yer.get() else { return };
    match o {
        UiEvent::Command(t) => {
            // Is yokken yazilan "kes" secimi keser (Ctrl+X).
            let kes = crate::sesli::kes_mi(&t) && !mesgul.load(Ordering::SeqCst);
            if crate::sesli::dur_komutu_mu(&t) && !kes {
                stop.stop();
                ses.sus();
                ui.notify("Durduruldu.");
                return;
            }
            let _ = isler.send((t, false));
        }
        UiEvent::Stop => {}
        UiEvent::ResumeByUser => stop.resume_by_user(),
        UiEvent::ModeRequest(m) => {
            let Some(e) = engine.upgrade() else { return };
            if m == Mode::Background && e.status().only_app.is_none() {
                ui.say("Arka plan modu için program --uygulama ile başlatılmalı.");
                return;
            }
            e.set_mode(m);
            ui.set_mode(m);
        }
        UiEvent::MicToggle => ses.dinle_ya_da_bitir(ui, stop, isler),
        UiEvent::MicHoldStart => ses.basili_baslat(ui, stop, isler),
        UiEvent::MicTap => ses.kisa_tik(),
        UiEvent::MicVazgec => ses.vazgec(),
        UiEvent::MicHoldEnd => ses.basili_bitir(),
        UiEvent::ChatModeToggle => ses.sohbet_ac_kapat(ui, stop, mesgul, isler),
        UiEvent::OpenSettings => match Ayarlar::ac() {
            Ok(_) => ui.say("Ayarlar açıldı (değişiklikler sonraki komutta geçerli olur)."),
            Err(e) => ui.notify(&e),
        },
        UiEvent::Quit => {
            stop.stop();
            let _ = cikis.send(());
        }
    }
}

/// Sabah ozetini gunde bir kez, kullanici bilgisayar basindayken gosterir.
fn sabah_bekle(engine: &Weak<Engine>, ui: &Ui) {
    std::thread::sleep(Duration::from_secs(8));
    while engine.strong_count() > 0 {
        if crate::bekle::kullanici_bosta().is_some_and(|b| b < Duration::from_secs(60)) {
            let a = Ayarlar::yukle();
            let kasa = crate::kasa::kasa_koku(a.kasa_klasoru.as_deref()).ok();
            if let Some(m) = crate::sabah::acilista_goster(a.sabah_ozeti, kasa.as_deref(), crate::hatirlat::listele) {
                ui.notify(&m);
            }
        }
        std::thread::sleep(Duration::from_secs(60));
    }
}

fn durum_izle(engine: &Weak<Engine>, ui: &Ui, stop: &StopToken, ses: &Ses, havuz: &Arc<model::Havuz>, sakli: &Sakli, mesgul: &AtomicBool) {
    let mut son = Status::Ready;
    let mut son_is = false;
    let mut son_vram_denetim = Instant::now();
    let ayar_zamani = || std::fs::metadata(veri_klasoru()?.join("ayarlar.json")).ok()?.modified().ok();
    let (mut ayar, mut son_ayar_denetim) = (ayar_zamani(), Instant::now());
    while let Some(e) = engine.upgrade() {
        let simdi = match stop.state() {
            GuardState::Stopped => Status::Stopped,
            _ if ses.dinliyor() => Status::Listening,
            GuardState::Paused => Status::Paused,
            GuardState::Ready if e.status().busy => Status::Working,
            GuardState::Ready => Status::Ready,
        };
        let is = mesgul.load(Ordering::SeqCst);
        if crate::canli::acik() && (simdi == Status::Stopped || !ses.sohbet_acik()) {
            if is && simdi != Status::Stopped { stop.stop(); }
            crate::canli::kapat();
            e.clear_overlay();
            ui.set_canli(0);
        }
        if !is && !crate::canli::acik() && e.ogretmen_mi() {
            e.ogretmen_ayarla(false);
        }
        drop(e);
        if is != son_is {
            ui.set_is(is);
            son_is = is;
        }
        if simdi != son {
            if simdi == Status::Stopped {
                ses.sohbet_kapat(ui);
                ses.sus();
                // "Dur", "iptal" ve iki Esc yarida kalan isten de vazgecirir.
                sakli.sil();
            }
            if simdi == Status::Paused {
                eprintln!("duraklatildi: {}", giris::pause_cause());
            }
            ui.set_status(simdi);
            son = simdi;
            // Acilmakta olan sureci bekleyebilir; durum once gorunsun.
            if simdi == Status::Stopped {
                havuz.kapat();
            }
        }
        if son_vram_denetim.elapsed() >= Duration::from_secs(60) {
            ses.vram_uyut_gerekirse();
            son_vram_denetim = Instant::now();
        }
        // Model ayari degistiyse bosta bekleyen Claude surecleri ilk istekten once yenilensin.
        if son == Status::Ready && son_ayar_denetim.elapsed() >= Duration::from_secs(2) {
            son_ayar_denetim = Instant::now();
            let yeni = ayar_zamani();
            if yeni != ayar {
                ayar = yeni;
                if let Some(e) = engine.upgrade() {
                    let h = havuz.clone();
                    let _ = baslat("model-tazele", move || h.tazele(&e));
                }
            }
        }
        let uyku_ms = if son == Status::Ready { 250 } else { 100 };
        std::thread::sleep(Duration::from_millis(uyku_ms));
    }
}

type Sor<'a> = &'a dyn Fn(&str) -> std::result::Result<String, String>;

/// Acik sinav sorusu varken yazilan sey cevap degil komut mu ("chrome'u ac", "muzigi durdur")?
fn komut_gibi(m: &str) -> bool {
    model::onek(m).is_some()
        || crate::aninda::sinifla(m).is_some()
        || crate::dogal::komut(m).is_some()
        || crate::mesaj::coz(m).is_some()
        || m.split_whitespace().count() > 1 && Parser::new().parse(m, 0) != Parsed::NotInstant
}

/// `/sohbet [ac|kapat]` -> surekli konusma acilsin mi? Zaten istenen durumdaysa soylenecek soz.
fn sohbet_istegi(arg: &str, acik: bool) -> std::result::Result<bool, &'static str> {
    match fold(arg).as_str() {
        "" => Ok(!acik),
        "ac" if acik => Err("Sürekli konuşma zaten açık."),
        "ac" => Ok(true),
        "kapat" if acik => Ok(false),
        "kapat" => Err("Sürekli konuşma zaten kapalı."),
        _ => Err("Kullanım: `/sohbet ac` ya da `/sohbet kapat`"),
    }
}

/// Suren is varken soylenen istek onu durdurmali mi? Ses ve medya tuslari ise karismaz.
fn isi_keser(m: &str) -> bool {
    use crate::aninda::AnindaKomut::*;
    !matches!(
        crate::aninda::sinifla(m),
        Some(SesAc | SesKis | SesSustur | MedyaOynatDuraklat | MedyaDurdur | MedyaBaslat | MedyaSonraki | MedyaOnceki)
    ) && !crate::ogrenilen::is_degil(m)
}

/// Zamanlayicidan gelen isin basligi: acik sinav sorusunun cevabi sayilmaz, suren isi kesmez.
const ZAMANLI: &str = "/zamanli";
const ZAMANLI_BEKLEME: Duration = Duration::from_secs(20 * 60);

struct Cubuk {
    ui: Ui,
    /// Masaustunde mikrofonun tek sahibi; sesli not da ondan alir.
    ses: Option<Arc<Ses>>,
    stop: StopToken,
    desktop: WinDesktop,
    parser: Parser,
    basla: Instant,
    /// Ekranda numaralari duran bakis.
    numarali: Option<u64>,
    /// Son akis kaydindan beri yapilanlar; None: tekrarlanamayan bir adim var.
    kayit: Option<Vec<Action>>,
    /// Cevap bekleyen istek ve sorusu; kisa cevap bunu tamamlar.
    yarim: Arc<Mutex<Option<AcikSoru>>>,
    /// "“Kankam” mi demek istedin?" sorusunu bekleyen mesaj.
    mesaj_sorusu: Arc<Mutex<Option<MesajSorusu>>>,
    /// Modelde suren gorev var.
    mesgul: Arc<AtomicBool>,
    /// Suren gorevin belirteci; yeni istek gelince yalniz o gorev kesilir.
    gorev: StopToken,
    /// Islenen komutun metni (gecmis kaydi icin).
    istek: String,
    /// Islenen is zamanlayicidan geldi: acik soruya cevap sayilmaz, kendisi de soru birakmaz.
    zamanlanmis: bool,
    havuz: Arc<model::Havuz>,
    /// Modelin sectigi ozellik buradan, yazilmis gibi ayni siraya girer.
    isler: Sender<(String, bool)>,
    /// Son `/ara` sonuclarinin dosya yollari (`/ac 1` ile acmak icin).
    son_arama: Arc<Mutex<Vec<String>>>,
    /// Cok turlu sohbet hafizasi (son 8 tur).
    sohbet: Arc<Mutex<crate::sohbet::Sohbet>>,
    /// Adim adim etkilesimli rehber oturumu.
    rehber: crate::rehber::RehberYonetici,
    calis: crate::calis::Calis,
    ders: crate::ders::Ders,
    bekle: crate::bekle::Bekle,
    gozcu: crate::gozcu::Gozcu,
    ogret: crate::ogret::Ogret,
    /// Son soylenen ayar dosyasi sorunu; ayni sorun her komutta yinelenmez.
    ayar_sorunu: Option<String>,
    /// Mikrofondan son duyulan istek; "hayır, … dedim" bundan ogrenir.
    duyulan: Option<(String, Instant)>,
    /// "WhatsApp'ı açayım mı?" sorusunun bekleyen komutu.
    tahmin: Option<(String, Instant)>,
    /// Kullanici dokundugu icin yarida kalan is; "devam et" surdurur.
    sakli: Sakli,
    /// "Ahmet'e şunu yazıyorum… Doğru mu?" sorusunu bekleyen mesaj.
    teyit: Arc<Mutex<Option<(crate::mesaj::Is, Instant)>>>,
    /// Islenen sozun sozcukleri ve duyulma guvenleri; yazilan istekte None.
    duyma: Option<Vec<(String, f32)>>,
    /// Sorulan soruyla birlikte sonraki goreve tasinan bilgi.
    ek: Arc<Mutex<Option<devam::Ek>>>,
    /// Suren isin istegi ve adimlari; canli modda soylenen duzeltme bununla birlesir.
    suren: SurenYeri,
    /// SolidWorks cizimi suruyor; cizim `mesgul` sayilmaz.
    cizim: Arc<AtomicBool>,
}

impl Cubuk {
    fn new(ui: Ui, stop: StopToken, mesgul: Arc<AtomicBool>, havuz: Arc<model::Havuz>, isler: Sender<(String, bool)>) -> Self {
        Cubuk {
            ui,
            gorev: stop.alt(),
            istek: String::new(),
            zamanlanmis: false,
            stop,
            desktop: WinDesktop::new(),
            parser: Parser::new(),
            basla: Instant::now(),
            numarali: None,
            kayit: Some(Vec::new()),
            yarim: Arc::default(),
            mesaj_sorusu: Arc::default(),
            mesgul,
            havuz,
            isler,
            ses: None,
            son_arama: Arc::default(),
            sohbet: Arc::new(Mutex::new(crate::sohbet::Sohbet::new())),
            rehber: crate::rehber::RehberYonetici::new(),
            calis: crate::calis::Calis::new(),
            ders: crate::ders::Ders::yeni(),
            bekle: crate::bekle::Bekle::yeni(),
            gozcu: Default::default(),
            ogret: crate::ogret::Ogret::varsayilan(Ayarlar::yukle().kisayol),
            ayar_sorunu: None,
            duyulan: None,
            tahmin: None,
            sakli: Sakli::default(),
            teyit: Arc::default(),
            duyma: None,
            ek: Arc::default(),
            suren: Arc::default(),
            cizim: Arc::default(),
        }
    }

    fn yeni_ayar_sorunu(&mut self) -> Option<String> {
        let yeni = Ayarlar::sorun();
        if yeni == self.ayar_sorunu {
            return None;
        }
        self.ayar_sorunu = yeni.clone();
        yeni
    }

    fn canli_komut(&mut self, e: &Arc<Engine>, k: crate::canli::Komut) -> String {
        use crate::canli::{self, Komut};
        match k {
            Komut::Durum => return canli::durum(),
            Komut::Yardim => return "“Canlı kontrolü aç”, “öğretmen modunu aç” ya da “canlı kontrolü kapat” diyebilirsin.".into(),
            Komut::Kapat => {
                if canli::acik() {
                    self.gorev.stop();
                    canli::kapat();
                    if let Some(s) = &self.ses { s.sohbet_kapat(&self.ui); s.sus(); }
                    e.clear_overlay();
                    if !self.mesgul.load(Ordering::SeqCst) { e.ogretmen_ayarla(false); }
                    self.sakli.sil();
                    *kilit(&self.suren) = None;
                    self.ui.set_canli(0);
                }
                return "Canlı Kontrol kapalı.".into();
            }
            _ => {}
        }
        if self.stop.state() != GuardState::Ready {
            return "Önce Ajan'ı devam ettir.".into();
        }
        if self.mesgul.load(Ordering::SeqCst) || e.status().busy {
            return "Önce süren işi durdur veya bitmesini bekle.".into();
        }
        let Some(s) = &self.ses else { return "Mikrofon hazır değil.".into() };
        let ogret = k == Komut::Ogretmen;
        self.sakli.sil();
        *kilit(&self.yarim) = None;
        *kilit(&self.ek) = None;
        *kilit(&self.suren) = None;
        e.clear_overlay();
        s.sohbet_baslat(&self.ui, &self.stop, &self.mesgul, &self.isler);
        if !s.sohbet_acik() { return "Mikrofon açılamadı.".into(); }
        canli::baslat(ogret);
        e.ogretmen_ayarla(ogret);
        self.ui.set_canli(canli::kip());
        canli::durum()
    }

    pub fn yap_secenekle(&mut self, e: &Arc<Engine>, metin: &str, sesli: bool) -> String {
        if let Some(k) = crate::canli::komut(metin, sesli) {
            return self.canli_komut(e, k);
        }
        // Mod is surerken degistiyse motorun siniri, eski is tamamen bitince ve yeni is baslamadan esitlenir.
        if e.ogretmen_mi() != crate::canli::ogretmen() {
            if let Some(m) = self.yol_ac() {
                return m;
            }
            e.ogretmen_ayarla(crate::canli::ogretmen());
        }
        // Ogretmen: dogrudan uygulama acma, makro, dosya ve hizli komut yollarini atla.
        if crate::canli::ogretmen() && !metin.starts_with(ZAMANLI) {
            if crate::dogal::komut(metin).is_some_and(|k| matches!(k.as_str(), "/sohbet kapat" | "/izle birak")) {
                return self.canli_komut(e, crate::canli::Komut::Kapat);
            }
            if metin.trim().starts_with('/') {
                return "Öğretmen açık. İşlem yapmak için önce “öğretmen modunu kapat” de.".into();
            }
            if matches!(fold(metin.trim().trim_end_matches(['.', '!'])).as_str(), "dur" | "durdur" | "iptal" | "vazgec" | "sus") {
                self.gorev.stop();
                if let Some(s) = &self.ses { s.agiz.sus(); }
                return "Durdurdum.".into();
            }
            if self.stop.state() != GuardState::Ready { return DURDU.into(); }
            self.zamanlanmis = false;
            if let Some(m) = self.yol_ac() { return m; }
            let (y, bitir) = self.gorev_ac(sesli);
            let e = e.clone();
            let istek = metin.trim().to_string();
            let is = baslat("ogretmen", move || {
                y.model(&e, istek, None, Seviye::Kolay, karar::Ekran::Goruntu, None, bitir);
            });
            return is.map_or_else(|x| x.to_string(), |_| String::new());
        }
        if let Some(is) = metin.strip_prefix(ZAMANLI) {
            self.duyma = None;
            return self.zamanli(e, is.trim());
        }
        if sesli && crate::aninda::acmaktan_vazgecti(metin) {
            self.duyma = None;
            return "Açma isteğini iptal ettim.".into();
        }
        self.duyma = if sesli { crate::sesli::sozcuk_guvenleri(metin) } else { None };
        // Buradan sonrasi kullanicinin kendi istegidir; son zamanli isin izi kalmasin.
        self.zamanlanmis = false;
        if let Some(yanit) = self.surdur(e, metin).or_else(|| self.teyit_cevabi(e, metin, sesli)).or_else(|| self.dikte(e, metin, sesli)) {
            return yanit;
        }
        if let Some(yanit) = self.canli_duzelt(e, metin, sesli) {
            return yanit;
        }
        // Birlesecek is yoksa "Dur, …" sozunun yalniz istek kismi islenir.
        let metin = if crate::canli::acik() { crate::sesli::dur_duzeltmesi(metin, None).unwrap_or(metin) } else { metin };
        if crate::canli::acik() && self.cizim.load(Ordering::SeqCst) && cizim_duzeltmesi(metin) {
            // Yarim cizim duzeltilemez: biter bitmez ayni parca uzerinde uygulanir. Durdurma beklemeyi de keser.
            self.ui.say("Çizim biter bitmez uygulayacağım…");
            let bas = Instant::now();
            while self.cizim.load(Ordering::SeqCst) && bas.elapsed() < CIZIM_BEKLE {
                if self.stop.state() != GuardState::Ready || !crate::canli::acik() {
                    return DURDU.into();
                }
                std::thread::sleep(Duration::from_millis(30));
            }
            if self.cizim.load(Ordering::SeqCst) {
                return "Çizim hâlâ sürüyor. Bitince düzeltmeni yeniden söyle.".into();
            }
        }
        // Soylenen istek suren isin yaninda fareye ve klavyeye dokunmasin.
        if sesli && self.mesgul.load(Ordering::SeqCst) && isi_keser(metin) {
            if let Some(m) = self.yol_ac() {
                return m;
            }
        }
        if let Some(yanit) = self.okunustan(e, metin, sesli) {
            return yanit;
        }
        self.isle(e, metin, false, sesli)
    }

    /// Canli modda is surerken verilen duzeltme: eski is kesilir, istegi ve adimlariyla birlesip surer.
    /// None: duzeltme degil ya da is o sirada bitti; cumle her zamanki yoldan gider.
    fn canli_duzelt(&mut self, e: &Arc<Engine>, metin: &str, sesli: bool) -> Option<String> {
        if !crate::canli::acik() || !self.mesgul.load(Ordering::SeqCst) || !duzeltme_mi(metin) {
            return None;
        }
        let once = kilit(&self.suren).clone()?;
        let teyit = sesli && !emin::emin_mi(self.duyma.as_deref().map(emin::en_zayif), metin);
        let engel = self.yol_ac();
        if self.stop.state() == GuardState::Stopped {
            return Some(engel.unwrap_or_else(|| DURDU.into()));
        }
        // Motora verilmis son eylem de bitmeden yenisi baslamaz.
        let bas = Instant::now();
        while engel.is_none() && e.status().busy && bas.elapsed() < Duration::from_secs(2) {
            std::thread::sleep(Duration::from_millis(5));
        }
        if engel.is_some() || e.status().busy {
            // Duzeltme kaybolmasin; "devam et" birlesik isi surdurur.
            // Beklerken yapilan adimlar da kayda girsin.
            let son = kilit(&self.suren).clone().unwrap_or(once);
            self.sakli.koy(son.duzeltilmis(metin, teyit, sesli));
            return Some("Önceki işlem henüz durmadı; düzeltmeni sakladım. Birazdan “devam et” de, sürdüreyim.".into());
        }
        // Eski is durana dek eklenen adimlar da alinir.
        let Yarim { istek, kalan, .. } = kilit(&self.suren).take()?.duzeltilmis(metin, teyit, sesli);
        let Kalan::Model { saglayici, seviye, ekran, adimlar, teyit } = kalan else { return None };
        yol_yaz("canli-duzeltme");
        self.istek = istek.clone();
        *kilit(&self.yarim) = None;
        *kilit(&self.ek) = None;
        *kilit(&self.mesaj_sorusu) = None;
        let (mut y, bitir) = self.gorev_ac(sesli);
        self.suren_yaz(&istek, saglayici, seviye, ekran, &adimlar, teyit);
        (y.yapilan, y.teyit) = (Some(adimlar), teyit);
        self.ui.say("Düzeltmeni aldım, işi sürdürüyorum…");
        let e = e.clone();
        let is = baslat("gorev", move || {
            devam::hazir_bekle(&y.stop, ELINI_CEK);
            y.model(&e, istek, saglayici, seviye, ekran, None, bitir);
        });
        Some(is.map_or_else(|x| x.to_string(), |_| String::new()))
    }

    /// Zamanlanmis is kullanicinin duzeltmesiyle birlesmez.
    fn suren_yaz(&self, istek: &str, saglayici: Option<Saglayici>, seviye: Seviye, ekran: karar::Ekran, adimlar: &str, teyit: bool) {
        if !self.zamanlanmis {
            *kilit(&self.suren) = Some(Suren { istek: istek.into(), saglayici, seviye, ekran, adimlar: adimlar.into(), teyit });
        }
    }

    /// "Devam et": yarida kalan isi surdurur. Saklanan is yoksa None; cumle her zamanki yoldan gider.
    fn surdur(&mut self, e: &Arc<Engine>, metin: &str) -> Option<String> {
        if self.stop.state() == GuardState::Stopped {
            self.sakli.sil();
        }
        if !self.sakli.var() {
            return None;
        }
        if devam::vazgec_mi(metin) {
            self.sakli.sil();
            return Some("Tamam, o işi bıraktım.".into());
        }
        // Acik rehberde yalin "devam" sonraki adimdir.
        if !devam::komut_mu(metin) || self.rehber.aktif_mi() && fold(metin.trim()) == "devam" {
            return None;
        }
        let y = self.sakli.al()?;
        if let Some(m) = self.yol_ac() {
            if self.stop.state() != GuardState::Stopped {
                self.sakli.koy(y);
            }
            return Some(m);
        }
        yol_yaz("devam");
        let Yarim { istek, sesli, kalan } = y;
        self.istek = istek.clone();
        Some(match kalan {
            Kalan::Hazir(is) => self.hazir_is(e, &istek, is, sesli),
            Kalan::Mesaj { is, asama, teyit } => self.mesajla(e, &istek, is, sesli, asama, teyit),
            Kalan::Model { saglayici, seviye, ekran, adimlar, teyit } => {
                let (mut y, bitir) = self.gorev_ac(sesli);
                self.suren_yaz(&istek, saglayici, seviye, ekran, &adimlar, teyit);
                (y.yapilan, y.teyit) = (Some(adimlar), teyit);
                let e = e.clone();
                let ekran = if ekran == karar::Ekran::Yok { karar::Ekran::Liste } else { ekran };
                self.ui.say("Kaldığım yerden sürdürüyorum…");
                let is = baslat("gorev", move || {
                    devam::hazir_bekle(&y.stop, ELINI_CEK);
                    let bilgi = onden_ac(&e, &y.stop, &istek, &|m| y.ui.say(m));
                    y.model(&e, istek, saglayici, seviye, ekran, bilgi, bitir);
                });
                is.map_or_else(|x| x.to_string(), |_| String::new())
            }
        })
    }

    /// "Doğru mu?" sorusunun cevabi. None: soru yok ya da cumle cevap degil.
    fn teyit_cevabi(&mut self, e: &Arc<Engine>, metin: &str, sesli: bool) -> Option<String> {
        let (is, _) = kilit(&self.teyit).take().filter(|(_, t)| t.elapsed() < MESAJ_SORU_SURESI)?;
        let is = match emin::cevap(&is, metin) {
            emin::Cevap::Gonder => is,
            emin::Cevap::Vazgec => return Some("Tamam, yazmadım.".into()),
            emin::Cevap::Degisti { is, sor: Some(soru) } => return Some(self.teyit_sor(is, soru)),
            emin::Cevap::Degisti { is, .. } if sesli && !self.duyuldu_mu(&is) => {
                let soru = emin::soru(&is);
                return Some(self.teyit_sor(is, soru));
            }
            emin::Cevap::Degisti { is, .. } => is,
            emin::Cevap::Baska => return None,
        };
        let istek = emin::istek(&is);
        self.istek = istek.clone();
        Some(self.mesajla(e, &istek, is, sesli, Asama::Once, false))
    }

    /// Kisi ve metin iyi duyuldu mu?
    fn duyuldu_mu(&self, is: &crate::mesaj::Is) -> bool {
        emin::emin_mi(self.duyma.as_ref().map(|s| emin::is_guveni(s, is)), &is.metin)
    }

    fn teyit_sor(&self, is: crate::mesaj::Is, soru: String) -> String {
        *kilit(&self.teyit) = Some((is, Instant::now()));
        soru
    }

    /// Sesle gelen ve iyi duyulmayan mesaj once gosterilir; "onaysiz calis" bunu kaldirmaz.
    fn mesaj_iste(&mut self, e: &Arc<Engine>, metin: &str, is: crate::mesaj::Is, sesli: bool) -> String {
        let emin = !sesli || self.duyuldu_mu(&is);
        if !emin && is.gonder {
            yol_yaz("teyit");
            let soru = emin::soru(&is);
            return self.teyit_sor(is, soru);
        }
        self.mesajla(e, metin, is, sesli, Asama::Once, !emin)
    }

    /// "Yazmaya başla" ve surerken yazilan "bitti". Obur cozumlerden once bakilir: "başla" uygulama adi sanilmasin.
    fn dikte(&mut self, e: &Arc<Engine>, metin: &str, sesli: bool) -> Option<String> {
        static SURUYOR: AtomicBool = AtomicBool::new(false);
        let suruyor = SURUYOR.load(Ordering::SeqCst);
        if suruyor && crate::dikte::bitir_mi(metin) {
            if let Some(s) = &self.ses {
                s.kaydi_bitir();
            }
            // Yazildiysa odak cubuktadir; kalan soz icin alana donsun.
            let _ = self.one_birak();
            return Some(String::new());
        }
        if !crate::dikte::baslat_mi(metin) {
            return None;
        }
        if suruyor {
            return Some(crate::dikte::DURUM.into());
        }
        if e.mode() != Mode::Drive {
            return Some("Dikte yalnız “Yap” kipinde çalışır.".into());
        }
        let Some(ses) = self.ses.clone() else { return Some("Mikrofon hazır değil.".into()) };
        if crate::ses_ayar::secili().bul().is_none() {
            return Some(crate::ses_ayar::MODEL_YOK.into());
        }
        if sesli {
            if let Some(m) = self.yol_ac() {
                return Some(m);
            }
        }
        let _ = self.one_birak();
        let (e, ui) = (e.clone(), self.ui.clone());
        Some(self.uzun_is("dikte", move |stop, _| {
            SURUYOR.store(true, Ordering::SeqCst);
            let _bitti = Bitince(|| {
                SURUYOR.store(false, Ordering::SeqCst);
                ui.dinleme_bitti();
            });
            let durdu = || stop.state() == GuardState::Stopped;
            let Some(m) = ses.mikrofon(&durdu)? else { return Err(DURDU.into()) };
            let kulak = crate::dikte::Kulak {
                dinle: &ses::kayit::dinle_denetimli,
                cevir: &|pcm, iptal| ses.dikte_yaz(pcm, iptal),
                bitir: &|| m.bitir(),
                dur: &|| durdu() || m.birakildi(),
                goster: &|sure, seviye| ui.dinleme_goster(sure, seviye),
            };
            let izin = |ad: &str| {
                let r = ConfirmRequest {
                    title: "Dikte".into(),
                    detail: format!("Söylediklerin “{ad}” penceresine yazılsın mı? Dikte bitene kadar yeniden sorulmaz."),
                    needs_click: true,
                    siradan: true,
                };
                izin_iste(&ui, &r, stop, Duration::from_secs(60))
            };
            crate::dikte::calistir(&e, stop, &kulak, (Arc::new(UiaElements::new()), Arc::new(WinDesktop::new())), &izin, &|s| ui.say(s))
        }))
    }

    /// Duzeltmeyi ("hayır, … dedim"), acik soruya evet'i ve bozuk duyulmus uygulama adini cozer.
    fn okunustan(&mut self, e: &Arc<Engine>, metin: &str, sesli: bool) -> Option<String> {
        if let Some(yanit) = crate::hatirla::soz(metin) {
            return Some(yanit);
        }
        if let Some(yanit) = crate::ogrenilen::soz(metin) {
            return Some(yanit);
        }
        const SURE: Duration = Duration::from_secs(120);
        let once = self.duyulan.take().filter(|(_, t)| t.elapsed() < SURE).map(|(m, _)| m);
        let soru = self.tahmin.take().filter(|(_, t)| t.elapsed() < MESAJ_SORU_SURESI).map(|(m, _)| m);
        if let Some(dogru) = crate::okunus::duzeltme(metin) {
            // Kisi adi kural olursa ileride baskasina mesaj gidebilir.
            let mesaj = |m: &str| crate::mesaj::coz(m).is_some();
            let ogrenilen = once.as_deref().filter(|o| !mesaj(o) && !mesaj(&dogru)).and_then(|o| crate::okunus::kural(o, &dogru)).filter(|(y, d)| crate::sozluk::ogren(y, d));
            if let Some((y, d)) = &ogrenilen {
                self.ui.notify(&format!("Öğrendim: “{y}” duyunca “{d}” anlayacağım. Yanlışsa “son öğrendiğini unut” de."));
            }
            // Acik sohbet ya da soru icindeki "hayır … dedim" yalniz sesle konusurken yeniden istektir.
            if once.is_some() || soru.is_some() {
                let y = self.surdur(e, &dogru).or_else(|| self.dikte(e, &dogru, sesli));
                return Some(y.unwrap_or_else(|| self.isle(e, &dogru, false, sesli)));
            }
            return None;
        }
        if let Some(k) = soru {
            match guvenlik::fold(metin).trim_matches(|c: char| !c.is_alphanumeric()) {
                "evet" | "ac" | "he" | "aynen" | "dogru" | "tamam" | "olur" => {
                    if let Some((y, d)) = once.as_deref().and_then(|o| crate::okunus::kural(o, &k)) {
                        crate::sozluk::ogren(&y, &d);
                    }
                    return Some(self.isle(e, &k, false, sesli));
                }
                "hayir" | "yok" | "vazgec" | "iptal" | "bosver" => return Some("Tamam, yapmadım.".into()),
                _ => {}
            }
        }
        if !sesli {
            return None;
        }
        self.duyulan = Some((metin.to_string(), Instant::now()));
        let soru_acik = kilit(&self.mesaj_sorusu).is_some() || self.calis.cevap_mi(metin);
        if soru_acik || crate::solidworks::cumle(metin).is_some() {
            return None;
        }
        self.uygulamadan(e, metin).or_else(|| self.ekrandan(e, metin))
    }

    /// Bozuk duyulmus "X aç" cumlesini bilinen ve kurulu uygulamalarla cozer.
    fn uygulamadan(&mut self, e: &Arc<Engine>, metin: &str) -> Option<String> {
        if !crate::okunus::olabilir(metin) || !crate::aninda::acma_belirsiz(metin) || crate::hazir::coz(metin).is_some() || crate::mesaj::coz(metin).is_some() {
            return None;
        }
        match crate::okunus::uygulama(metin, &crate::aninda::okunuslar(), &ogeler::uygulama_adlari())? {
            crate::okunus::Tahmin::Ac(ad) => {
                self.ui.say(&format!("“{metin}” → {ad} aç"));
                Some(self.isle(e, &format!("{ad} aç"), false, true))
            }
            crate::okunus::Tahmin::Sor(ad) => {
                self.tahmin = Some((format!("{ad} aç"), Instant::now()));
                Some(format!("“{metin}” duydum. {ad} uygulamasını açayım mı?"))
            }
        }
    }

    /// Soylenen adi ondeki pencerenin dugmeleriyle cozer (`ekrana_gore` ayari).
    fn ekrandan(&mut self, e: &Arc<Engine>, metin: &str) -> Option<String> {
        use crate::ekran_soz::{coz, ekran_adlari, eyleme_cevir, olabilir, Cozum};
        // Sorunun cevabi ekrandaki bir dugme sanilmasin.
        if kilit(&self.yarim).as_ref().is_some_and(|s| s.cevabi_mi(metin)) {
            return None;
        }
        if !olabilir(metin) || !Ayarlar::yukle().ekrana_gore || crate::ogret::is_cumlesi(metin, || self.ogret.adlar()).is_some() {
            return None;
        }
        // Kurulu uygulamanin tam adi soylendiyse bozuk duyulmamistir.
        if guvenlik::fold(metin).trim_end_matches(|c: char| !c.is_alphanumeric()).ends_with(" ac") && !crate::aninda::acma_belirsiz(metin) {
            return None;
        }
        let (adlar, sw) = ekran_adlari(&self.desktop)?;
        match coz(metin, &adlar) {
            Cozum::Aynen => None,
            Cozum::Duzelt(c) => {
                self.ui.say(&format!("“{metin}” → {c}"));
                Some(self.isle(e, &eyleme_cevir(&c, sw), false, true))
            }
            Cozum::Sor { cumle, .. } => {
                // Ekrandaki ada verilen "evet" kalici sozluk kurali olmaz: kural sonraki mesaj ve notlari da degistirirdi.
                self.duyulan = None;
                self.tahmin = Some((eyleme_cevir(&cumle, sw), Instant::now()));
                Some(format!("“{metin}” duydum. “{cumle}” mı demek istedin?"))
            }
        }
    }

    fn zamanli(&mut self, e: &Arc<Engine>, is: &str) -> String {
        // Durdurulmusken yapilamaz; tek seferlik is listeden silindiginden devam edilmesi beklenir.
        let durdu = |s: &StopToken| s.state() == GuardState::Stopped;
        if self.mesgul.load(Ordering::SeqCst) || self.ogret.aktif_mi() || crate::canli::ogretmen() || durdu(&self.stop) {
            let (mesgul, ogret, isler, ui) = (self.mesgul.clone(), self.ogret.clone(), self.isler.clone(), self.ui.clone());
            let stop = self.stop.clone();
            let is = is.to_string();
            let _ = baslat("zamanli-bekle", move || {
                let bas = Instant::now();
                while mesgul.load(Ordering::SeqCst) || ogret.aktif_mi() || crate::canli::ogretmen() || durdu(&stop) {
                    if bas.elapsed() > ZAMANLI_BEKLEME {
                        return ui.notify(&format!("Zamanlanmış iş yapılamadı, Ajan durdurulmuştu, öğretmen modu açıktı ya da başka bir iş sürüyordu: {is}"));
                    }
                    std::thread::sleep(Duration::from_secs(1));
                }
                let _ = isler.send((format!("{ZAMANLI} {is}"), false));
            });
            return String::new();
        }
        let cevap = self.isle(e, is, true, false);
        if cevap.is_empty() {
            // Is arkada suruyor; sonucunu kendisi bildirir.
            self.ui.say(&format!("⏰ {is}"));
            return cevap;
        }
        format!("⏰ {is}\n{cevap}")
    }

    fn isle(&mut self, e: &Arc<Engine>, metin: &str, zamanli: bool, sesli: bool) -> String {
        let trim = metin.trim();
        self.istek = trim.to_string();
        self.zamanlanmis = zamanli;
        e.yeni_istek();
        let low = trim.to_lowercase();
        let kok = guvenlik::fold(trim.split_whitespace().next().unwrap_or_default());
        if !zamanli {
            let bekleyen = kilit(&self.mesaj_sorusu).take().filter(|s| s.zaman.elapsed() < MESAJ_SORU_SURESI);
            match bekleyen.and_then(|s| mesaj_cevabi(s, trim)) {
                Some(Some(is)) if self.modelsiz_olur(e) => return self.mesajla(e, &emin::istek(&is), is, sesli, Asama::Once, false),
                Some(None) => return "Tamam, yazmadım.".into(),
                _ => {}
            }
        }
        // Yeni is eskisinin yerini alir; ses ve sarki tuslari almaz.
        let keser = isi_keser(trim);
        if keser {
            self.sakli.yeni_is(zamanli);
        }
        // Zamanlama cumlesi icindeki isi baska ozellik kapmasin diye en once bakilir.
        if !zamanli {
            if let Some(k) = crate::zamanla::cumle(trim) {
                return self.isle(e, &k, false, sesli);
            }
        }
        if let Some(m) = crate::calis::bul::niyet(trim) {
            let c = self.calis.clone();
            return self.sorarak(e, "calis", move |sor, iptal, durum| c.isle(&m, sor, iptal, durum));
        }
        if kok == "/calis" || !zamanli && self.calis.cevap_mi(trim) && !komut_gibi(trim) {
            let (c, m) = (self.calis.clone(), trim.to_string());
            return self.sorarak(e, "calis", move |sor, iptal, durum| c.isle(&m, sor, iptal, durum));
        }
        if let Some(k) = crate::dogal::komut(trim) {
            if !zamanli && keser {
                *kilit(&self.yarim) = None;
            }
            // Uretilen komut `/` ile baslar; ikinci kez buraya girmez.
            return self.isle(e, &k, zamanli, sesli);
        }
        crate::solidworks::is_basladi();
        if let Some(k) = crate::ogret::is_cumlesi(trim, || self.ogret.adlar()) {
            return self.isle(e, &k, zamanli, sesli);
        }
        let arg = trim.split_once(char::is_whitespace).map_or("", |(_, s)| s.trim()).to_string();
        if kok == "/zamanla" {
            // Bir isin kendisi yeni is kuramaz.
            return if zamanli { "Zamanlanmış bir iş yeni iş kuramaz.".into() } else { crate::zamanla::komut_isle(&arg) };
        }
        if kok == "/cikis" {
            return if crate::kilit::kapat_isaretle() { "Kapanıyorum.".into() } else { "Kapatamadım; tepsi simgesinden Çıkış'ı seç.".into() };
        }
        if kok == "/ogrenilen" {
            return if zamanli { "Öğrendiklerime zamanlanmış iş dokunamaz.".into() } else { crate::ogrenilen::komut_isle(&arg) };
        }
        if kok == "/ogret" {
            return self.ogret_komutu(e, arg);
        }
        if kok == "/seslicevap" {
            let m = crate::agiz::ayar_komutu(&arg);
            // Acik konusmada hemen gecerli olsun.
            if let Some(s) = self.ses.as_ref() {
                match fold(&arg).as_str() {
                    "ac" if s.sohbet_acik() && !s.agiz.acik_mi() => s.agiz.ac(),
                    "kapat" => s.agiz.kapat(),
                    _ => {}
                }
            }
            return m;
        }
        if kok == "/izle" {
            let (e2, ui, ui2) = (Arc::downgrade(e), self.ui.clone(), self.ui.clone());
            let sor = Box::new(move |i: &str, s: &StopToken| {
                let e = e2.upgrade().ok_or("Ajan kapanıyor.")?;
                model::duz_sor(&e, s, i)
            });
            return self.gozcu.komut_isle(&arg, &self.stop, &self.mesgul, sor, Arc::new(move |m| ui.notify(m)), Arc::new(move |on, p| ui2.set_izleme(on, p)));
        }
        if kok == "/ekranagore" {
            return crate::ekran_soz::ayar_komutu(&arg);
        }
        if kok == "/duzelt" {
            let _ = self.one_birak();
            let e2 = e.clone();
            return self.uzun_is("duzelt", move |stop, durum| {
                let bitti = || stop.state() == GuardState::Stopped;
                durum("Yazı düzeltiliyor…");
                crate::yazi_duzelt::duzelt(&e2, stop, &arg, &|i| model::duz_sor(&e2, stop, i), &bitti, durum)
            });
        }
        if kok == "/tablo" {
            self.ui.say("Tablo okunuyor…");
            let _ = self.one_birak();
            let (e, ui, stop) = (e.clone(), self.ui.clone(), self.stop.alt());
            let _ = baslat("tablo", move || {
                ui.notify(&crate::tablo::komut_isle(&e, &arg, &|| stop.state() == GuardState::Stopped, &|s| ui.say(s)));
            });
            return String::new();
        }
        if kok == "/bakim" {
            self.ui.say("Bilgisayara bakılıyor…");
            let (ui, stop) = (self.ui.clone(), self.stop.alt());
            let deneme = e.mode() == Mode::DryRun;
            let _ = baslat("bakim", move || {
                let onayla = |plan: &str| {
                    let r = ConfirmRequest { title: "Geçici dosyalar temizlensin mi?".into(), detail: plan.into(), needs_click: false, siradan: false };
                    !deneme && izin_iste(&ui, &r, &stop, Duration::from_secs(120))
                };
                ui.notify(&crate::bakim::komut_isle(&arg, &onayla, &|| stop.state() == GuardState::Stopped, &|s| ui.say(s)));
            });
            return String::new();
        }
        if kok == "/toplu" {
            let (ui, stop) = (self.ui.clone(), self.stop.alt());
            let deneme = e.mode() == Mode::DryRun;
            let _ = baslat("toplu", move || {
                let onayla = |plan: &str| {
                    let r = ConfirmRequest { title: "Dosyalarda bu iş yapılsın mı?".into(), detail: plan.into(), needs_click: false, siradan: true };
                    !deneme && izin_iste(&ui, &r, &stop, Duration::from_secs(120))
                };
                ui.notify(&crate::toplu::komut_isle(&arg, &onayla, &|| stop.state() == GuardState::Stopped, &|s| ui.say(s)));
            });
            return String::new();
        }
        // Dugme gibi cevirmez: "kapat" kapaliyi acmaz.
        if kok == "/sohbet" {
            let Some(s) = &self.ses else { return "Mikrofon hazır değil.".into() };
            return match sohbet_istegi(&arg, s.sohbet_acik()) {
                Ok(true) => {
                    s.sohbet_baslat(&self.ui, &self.stop, &self.mesgul, &self.isler);
                    String::new()
                }
                Ok(false) => {
                    s.sohbet_kapat(&self.ui);
                    String::new()
                }
                Err(m) => m.into(),
            };
        }
        // Sayfanin komutlari: cumleden ya da modelden gelirse arayuze geri verilir.
        if low == "/yenisohbet" {
            self.ui.web_komutu("/temizle");
            return String::new();
        }
        if matches!(low.as_str(), "/ayarlar" | "/gecmis" | "/tema" | "/tema koyu" | "/tema acik" | "/pano" | "/goster" | "/yap") {
            self.ui.web_komutu(&low);
            return String::new();
        }
        if let Some(ad) = sorulan_klasor(&kok, &arg) {
            self.ui.say("Klasöre bakılıyor…");
            let (ui, stop) = (self.ui.clone(), self.stop.alt());
            let deneme = e.mode() == Mode::DryRun;
            let _ = baslat("duzenle", move || {
                let onayla = |plan: &str| {
                    let r = ConfirmRequest { title: "Klasör düzenlensin mi?".into(), detail: plan.into(), needs_click: false, siradan: true };
                    !deneme && izin_iste(&ui, &r, &stop, Duration::from_secs(120))
                };
                ui.notify(&crate::araclar::sorarak_duzenle(&ad, &onayla));
            });
            return String::new();
        }
        if matches!(kok.as_str(), "/kasa" | "/beyin") {
            let soru = trim.split_once(char::is_whitespace).map_or("", |(_, s)| s).to_string();
            self.ui.say("Notlarına bakılıyor…");
            return self.sorarak(e, "kasa", move |sor, iptal, _| {
                crate::kasa::kasa_koku(Ayarlar::yukle().kasa_klasoru.as_deref())
                    .and_then(|k| crate::kasa::sor_kasa(&k, &soru, crate::sesnot::simdi_zaman_damgasi().split(' ').next().unwrap_or_default(), sor, iptal))
                    .unwrap_or_else(|x| x)
            });
        }
        if matches!(kok.as_str(), "/ciz" | "/solidworks") {
            if self.mesgul.load(Ordering::SeqCst) {
                return MESGUL.into();
            }
            let tarif = trim.split_once(char::is_whitespace).map_or("", |(_, s)| s).to_string();
            if e.mode() == Mode::DryRun {
                return "Deneme modu, hiçbir şey çizilmedi.".into();
            }
            if crate::solidworks::adim_mi(&tarif) {
                // Secilen arac kullanicinin faresini SolidWorks'te beklesin.
                let _ = self.one_birak();
            } else {
                self.ui.say("Çizim hazırlanıyor…");
            }
            let (ui, stop) = (self.ui.clone(), self.stop.alt());
            self.cizim.store(true, Ordering::SeqCst);
            let suruyor = CizimBitti(self.cizim.clone());
            return self.sorarak(e, "ciz", move |sor, iptal, durum| {
                let _suruyor = suruyor;
                let onayla = |o: &str| {
                    let r = ConfirmRequest { title: "SolidWorks'te çizilsin mi?".into(), detail: o.into(), needs_click: false, siradan: true };
                    izin_iste(&ui, &r, &stop, Duration::from_secs(120))
                };
                crate::solidworks::ciz(&tarif, sor, &onayla, iptal, durum).unwrap_or_else(|x| x)
            });
        }
        if kok == "/ders" {
            return self.ders_komutu(e, trim.split_once(char::is_whitespace).map_or("", |(_, s)| s.trim()));
        }
        if kok == "/bekle" {
            let arg = trim.split_once(char::is_whitespace).map_or("", |(_, s)| s).to_string();
            let (b, ui, ui2) = (self.bekle.clone(), self.ui.clone(), self.ui.clone());
            let _ = baslat("bekle-kur", move || ui.notify(&b.komut_isle(&arg, Arc::new(move |s: &str| ui2.notify(s)))));
            return String::new();
        }
        if kok == "/sabah" {
            let ui = self.ui.clone();
            let _ = baslat("sabah", move || {
                let kasa = crate::kasa::kasa_koku(Ayarlar::yukle().kasa_klasoru.as_deref()).ok();
                let m = crate::sabah::simdiki(kasa.as_deref(), &crate::hatirlat::listele());
                ui.notify(if m.is_empty() { "Yaklaşan sınav, hatırlatıcı ya da yarım iş yok." } else { &m });
            });
            return String::new();
        }
        if low == "/indeksle" {
            self.ui.say("Dosyalar yerel GPU ile indeksleniyor…");
            let ui = self.ui.clone();
            let _ = baslat("indeksle", move || {
                let ayar = Ayarlar::yukle();
                let msj = match crate::hafiza::indeksle(&ayar) {
                    Ok(s) => s,
                    Err(err) => format!("İndeksleme hatası: {err}"),
                };
                ui.notify(&msj);
            });
            return String::new();
        }
        if matches!(kok.as_str(), "/ara" | "/bul") && !arg.is_empty() {
            self.ui.say("Aranıyor…");
            let sorgu = arg;
            let ui = self.ui.clone();
            let son = self.son_arama.clone();
            let _ = baslat("ara", move || {
                let ayar = Ayarlar::yukle();
                let (ozet, yollar) = crate::hafiza::arama_sonuclari(&ayar, &sorgu);
                *kilit(&son) = yollar;
                ui.notify(&ozet);
            });
            return String::new();
        }
        if kok == "/ac" {
            let Ok(no) = arg.parse::<usize>() else {
                return "Örnek kullanım: `/ac 1`".into();
            };
            let yol = kilit(&self.son_arama).get(no.wrapping_sub(1)).cloned();
            let Some(yol) = yol else {
                return format!("{no} numaralı arama sonucu yok; önce `/ara <konu>` yaz.");
            };
            return match arayuz::dosya_ac(&yol) {
                Ok(true) => format!("Açıldı: `{yol}`"),
                Ok(false) => format!("Bu dosya çalıştırılabilir türde; açmadım, klasöründe gösterdim: `{yol}`"),
                Err(err) => format!("Dosya açılamadı: {err}"),
            };
        }
        if low == "/oku" || low == "/ocr" {
            self.ui.say("Ekran yerel OCR ile okunuyor…");
            let _ = self.one_birak();
            let (eng, ui) = (e.clone(), self.ui.clone());
            let _ = baslat("ocr", move || {
                let msj = match crate::goruntu::ekran_ocr(&eng) {
                    Ok(s) => format!("**Ekrandaki metin (yerel OCR):**\n{}", s.chars().take(1400).collect::<String>()),
                    Err(err) => err,
                };
                ui.notify(&msj);
            });
            return String::new();
        }
        if low == "/gor" || low == "/gör" || low.starts_with("/gor ") || low.starts_with("/gör ") {
            self.ui.say("Yerel Vision ekrana bakıyor…");
            let soru = trim.split_once(' ').map_or("", |(_, s)| s).to_string();
            let _ = self.one_birak();
            let (eng, ui) = (e.clone(), self.ui.clone());
            let _ = baslat("gor", move || {
                let ayar = Ayarlar::yukle();
                let msj = match crate::goruntu::yerel_gor(&eng, &ayar, &soru) {
                    Ok(s) => s,
                    Err(err) => err,
                };
                ui.notify(&msj);
            });
            return String::new();
        }
        if low == "/kirp" || low == "/kırp" || low.starts_with("/kirp ") || low.starts_with("/kırp ") {
            self.ui.say("Ekran bölgesi seç (Esc: iptal)…");
            let soru = trim.split_once(' ').map_or("", |(_, s)| s).to_string();
            let _ = self.one_birak();
            let ui = self.ui.clone();
            let _ = baslat("kirp", move || {
                let ayar = Ayarlar::yukle();
                let msj = crate::kirp::kirp_ve_sor(&ayar, &soru).unwrap_or_else(|e| e);
                ui.notify(&msj);
            });
            return String::new();
        }
        if kok == "/tarayici" {
            self.ui.say("Ajan tarayıcısı…");
            let (eng, ui, stop) = (e.clone(), self.ui.clone(), self.stop.clone());
            let _ = baslat("tarayici", move || ui.notify(&crate::tarayici::komut_isle(&eng, &arg, &stop)));
            return String::new();
        }
        if low == "/sekmeler" {
            self.ui.say("Tarayıcı sekmeleri okunuyor…");
            let (eng, ui) = (e.clone(), self.ui.clone());
            let _ = baslat("sekmeler", move || {
                ui.notify(&crate::tarayici::sekmeler_ozet(&eng));
            });
            return String::new();
        }
        if low == "/beceri" || low.starts_with("/beceri ") {
            let arg = trim.split_once(' ').map_or("", |(_, s)| s);
            return crate::beceri::komut_isle(arg);
        }
        if low == "/temizle" {
            kilit(&self.sohbet).temizle();
            // Acik tutulan model sureci eski konusmayi hatirlar.
            if !self.mesgul.load(Ordering::SeqCst) {
                self.havuz.kapat();
            }
            return String::new();
        }
        if low == "/not" || low.starts_with("/not ") {
            let arg = trim.split_once(' ').map_or("", |(_, s)| s);
            return crate::notlar::not_komut_isle(arg);
        }
        if low == "/rutin" || low.starts_with("/rutin ") {
            let arg = trim.split_once(' ').map_or("", |(_, s)| s);
            return crate::notlar::rutin_komut_isle(arg);
        }
        if low == "/hatirlat" || low == "/hatırlat" || low.starts_with("/hatirlat ") || low.starts_with("/hatırlat ") {
            let arg = trim.split_once(' ').map_or("", |(_, s)| s);
            return crate::hatirlat::komut_isle(arg);
        }
        if low == "/sozluk" || low == "/sözlük" || low.starts_with("/sozluk ") || low.starts_with("/sözlük ") {
            let arg = trim.split_once(' ').map_or("", |(_, s)| s);
            return crate::sozluk::komut_isle(arg);
        }
        if kok == "/ses-ayari" {
            // Zamanlanmis is kullanici basinda degilken mikrofonu acmasin.
            let Some(ses) = self.ses.as_ref().filter(|_| !zamanli) else { return "Mikrofon hazır değil.".into() };
            return crate::ses_ayar::komut_isle(&arg, ses, &self.ui, &self.stop, self.mesgul.load(Ordering::SeqCst));
        }
        if low == "/panolar" || low.starts_with("/panolar ") {
            return crate::panolar::komut_isle(trim);
        }
        if low == "/baslangic" || low == "/başlangıç" || low.starts_with("/baslangic ") || low.starts_with("/başlangıç ") {
            return crate::baslangic::komut_isle(trim);
        }
        if kok == "/dosya" && !arg.is_empty() {
            let (yol, soru) = crate::dosya_birak::argumanlari_ayir(&arg);
            self.ui.say("Dosya analiz ediliyor (yerel GPU)…");
            let ui = self.ui.clone();
            let _ = baslat("dosya", move || {
                let a = Ayarlar::yukle();
                let msj = crate::dosya_birak::dosya_incele(&a, &yol, &soru).unwrap_or_else(|e| e);
                ui.notify(&msj);
            });
            return String::new();
        }
        if low == "/rehber" || low.starts_with("/rehber ") {
            let arg = trim.split_once(' ').map_or("", |(_, s)| s).trim();
            if arg.is_empty() {
                return self.rehber.durum();
            }
            if arg.eq_ignore_ascii_case("kapat") || arg.eq_ignore_ascii_case("bitir") {
                return self.rehber.kapat();
            }
            self.ui.say("Adım adım rehber hazırlanıyor…");
            let (mut r, ui, hedef) = (self.rehber.clone(), self.ui.clone(), arg.to_string());
            let _ = baslat("rehber", move || {
                let a = Ayarlar::yukle();
                ui.notify(&r.baslat(&a, &hedef));
            });
            return String::new();
        }
        if low == "/sonraki" || (self.rehber.aktif_mi() && matches!(low.as_str(), "sonraki" | "sonraki adım" | "sonraki adim" | "devam")) {
            return self.rehber.sonraki();
        }
        if low == "/duzenle" || low == "/düzenle" || low.starts_with("/duzenle ") || low.starts_with("/düzenle ") {
            return crate::araclar::duzenle_komut_isle(trim);
        }
        if low == "/gorsel" || low == "/görsel" || low.starts_with("/gorsel ") || low.starts_with("/görsel ") {
            self.ui.say("Görsel işleniyor…");
            let (ui, arg) = (self.ui.clone(), trim.to_string());
            let _ = baslat("gorsel", move || {
                ui.notify(&crate::araclar::gorsel_komut_isle(&arg));
            });
            return String::new();
        }
        if low == "/zaman" || low.starts_with("/zaman ") {
            let adet = trim.split_once(' ').and_then(|(_, s)| s.trim().parse().ok()).unwrap_or(12);
            return crate::zaman_cizelgesi::zaman_cizelgesi(adet);
        }
        if low == "/geri" {
            let duzen = crate::araclar::son_duzenleme_zamani();
            if crate::toplu::son_zaman().is_some_and(|t| duzen.is_none_or(|d| t > d)) {
                return self.isle(e, "/toplu geri", zamanli, sesli);
            }
            return crate::zaman_cizelgesi::geri_al();
        }
        if low == "/makro" || low.starts_with("/makro ") {
            let arg = trim.split_once(' ').map_or("", |(_, s)| s);
            return crate::zaman_cizelgesi::makro_olustur(arg);
        }
        if low == "/youtube" || low == "/sayfa" || low.starts_with("/youtube ") || low.starts_with("/sayfa ") {
            let arg = trim.split_once(' ').map_or(
                if low.starts_with("/youtube") { "youtube".to_string() } else { String::new() },
                |(_, s)| s.to_string(),
            );
            self.ui.say("Özet çıkarılıyor (yerel GPU)…");
            let ui = self.ui.clone();
            let _ = baslat("ozet", move || {
                let a = Ayarlar::yukle();
                let msj = crate::ozet::ozetle(&a, &arg).unwrap_or_else(|e| e);
                ui.notify(&msj);
            });
            return String::new();
        }
        if low == "/vram" || low.starts_with("/vram ") {
            let arg = trim.split_once(' ').map_or("", |(_, s)| s).to_string();
            self.ui.say("GPU belleği kontrol ediliyor…");
            let ui = self.ui.clone();
            let _ = baslat("vram", move || {
                let ayar = Ayarlar::yukle();
                ui.notify(&crate::gpu::komut_isle(&ayar.ollama_url, &arg));
            });
            return String::new();
        }
        if low == "/sistem" {
            self.ui.say("Sistem ve sıcaklık durumu okunuyor…");
            let ui = self.ui.clone();
            let _ = baslat("sistem", move || {
                ui.notify(&crate::sistem::rapor());
            });
            return String::new();
        }
        if low == "/hiz" || low == "/hız" {
            self.ui.say("Hız profili ölçülüyor…");
            let (eng, ui) = (e.clone(), self.ui.clone());
            let _ = baslat("hiz-profili", move || {
                let ayar = Ayarlar::yukle();
                ui.notify(&crate::temizlik::hiz_profili(&eng, &ayar));
            });
            return String::new();
        }
        if low == "/sesnot" {
            // Zamanlanmis is kullanici basinda degilken mikrofonu acmasin.
            if zamanli {
                return "Zamanlanmış iş mikrofonu açamaz; “sesli not al” de.".into();
            }
            self.ui.say("Sesli not dinleniyor… (konuş, bitince 2 sn sus)");
            let (ui, st, ses) = (self.ui.clone(), self.stop.clone(), self.ses.clone());
            let _ = baslat("sesnot", move || {
                let Some(ses) = ses else { return ui.notify("Mikrofon hazır değil.") };
                let a = Ayarlar::yukle();
                let msj = crate::sesnot::kaydet_sesli_not(
                    &a.ollama_url,
                    &a.ollama_model,
                    &|| st.state() == GuardState::Stopped,
                    &|s| ui.say(s),
                    &crate::sesnot::Kulak {
                        dinle: &|ayar, iptal| ses.not_dinle(ayar, iptal),
                        cevir: &|pcm| ses.not_yaz(pcm),
                    },
                )
                .unwrap_or_else(|e| e);
                ui.notify(&msj);
            });
            return String::new();
        }
        if matches!(low.as_str(), "/cevir" | "/çevir" | "/ozetle" | "/özetle" | "/acikla" | "/açıkla") {
            // Ctrl+C suren isin (ya da diktenin) penceresine ve panosuna karismasin.
            if self.mesgul.load(Ordering::SeqCst) {
                return MESGUL.into();
            }
            let islem = low.trim_start_matches('/').to_string();
            let _ = self.one_birak();
            match crate::secili::secili_metni_al(e) {
                Ok(secili) => {
                    let istem = crate::secili::istem_hazirla(&islem, &secili);
                    // Baskasinin yazisi olabilir: arac verilmeyen modele gider.
                    self.ui.say("Seçili metin okunuyor…");
                    let sohbet = self.sohbet.clone();
                    return self.sorarak(e, "secili", move |sor, _, _| match sor(&istem) {
                        Ok(m) => {
                            kilit(&sohbet).ekle(&format!("/{islem} (seçili metin)"), &m);
                            m
                        }
                        Err(x) => x,
                    });
                }
                Err(err) => return err,
            }
        }
        if let Some((s, istek)) = model::onek(metin) {
            return self.modele(e, istek, Some(s), sesli);
        }
        let engel = if self.stop.state() == GuardState::Stopped {
            Some(DURDU)
        } else {
            match e.mode() {
                Mode::DryRun => Some("Deneme modu, hiçbir şeye dokunulmadı."),
                Mode::Guide => Some("Göster modundayım, dokunmadım. Yapmam için `/yap` yaz."),
                _ if e.status().only_app.is_some() => Some("Yalnız seçili uygulama kullanılabilir."),
                _ => None,
            }
        };
        // Ayni metinde dogal komut ve ogrenme kurallarini bir turda tekrar tarama.
        let keser = || if trim.len() == metin.len() { keser } else { isi_keser(metin) };
        // Soylenen istek isi zaten kesti; yazilan, suren isin penceresini elinden almasin.
        if !sesli
            && self.mesgul.load(Ordering::SeqCst)
            && crate::aninda::sinifla(metin).is_some_and(|k| k != crate::aninda::AnindaKomut::EkraniKilitle)
            && keser()
        {
            return MESGUL.into();
        }
        if let Some(yanit) = crate::aninda::dene_calistir(metin, engel) {
            // Araya baska is girdi: eski sorunun cevabi artik beklenmez.
            if !zamanli && keser() {
                *kilit(&self.yarim) = None;
            }
            return yanit;
        }
        if self.modelsiz_olur(e) {
            if let Some(is) = crate::mesaj::coz(metin) {
                return self.mesaj_iste(e, metin, is, sesli);
            }
            if let Some(is) = crate::hazir::coz(metin) {
                return self.hazir_is(e, metin, is, sesli);
            }
        }
        let p = self.parser.parse(metin, self.basla.elapsed().as_millis() as u64);
        if p == Parsed::NotInstant {
            return self.modele(e, metin, None, sesli);
        }
        if p != Parsed::Stop && self.mesgul.load(Ordering::SeqCst) {
            return MESGUL.into();
        }
        if !zamanli {
            *kilit(&self.yarim) = None;
        }
        match self.calistir(e, p) {
            Ok(s) => s,
            Err(Error::Stopped) => DURDU.into(),
            Err(x) => x.to_string(),
        }
    }

    fn ogret_komutu(&mut self, e: &Arc<Engine>, arg: String) -> String {
        let (o, ui, e2) = (self.ogret.clone(), self.ui.clone(), e.clone());
        let bildir: crate::ogret::Bildir = Arc::new(move |s: &str| ui.notify(s));
        let ilk = fold(arg.split_whitespace().next().unwrap_or_default());
        if matches!(ilk.as_str(), "yap" | "devam") {
            if o.aktif_mi() {
                return "Önce süren öğretmeyi bitir: `öğretme bitti, adı …` yaz.".into();
            }
            let _ = self.one_birak();
            return self.uzun_is("ogret", move |stop, durum| o.komut(&arg, &e2, stop, bildir, durum));
        }
        if matches!(ilk.as_str(), "" | "basla") && self.mesgul.load(Ordering::SeqCst) {
            return MESGUL.into();
        }
        o.komut(&arg, e, &self.stop, bildir, &|_| {}).unwrap_or_else(|x| x)
    }

    /// Girdi gonderen isi model gorevi gibi yurutur: yeni istek ya da "dur" onu keser.
    fn uzun_is(&mut self, ad: &str, f: impl FnOnce(&StopToken, &dyn Fn(&str)) -> std::result::Result<String, String> + Send + 'static) -> String {
        if self.stop.state() == GuardState::Stopped {
            return DURDU.into();
        }
        if self.mesgul.swap(true, Ordering::SeqCst) {
            return MESGUL.into();
        }
        *kilit(&self.suren) = None;
        self.gorev = self.stop.alt();
        let bitir = Birak(self.mesgul.clone(), self.suren.clone(), self.gorev.clone());
        let (stop, genel, ui) = (self.gorev.clone(), self.stop.clone(), self.ui.clone());
        match baslat(ad, move || {
            let m = match f(&stop, &|s| ui.say(s)) {
                // Yeni istek yuzunden kesildi: eski isin iletisi yenisinin ustune yazilmasin.
                Err(_) if yerini_aldi(&stop, &genel) => return drop(bitir),
                r => r.unwrap_or_else(|x| x),
            };
            ui.notify(&m);
            drop(bitir);
        }) {
            Ok(()) => String::new(),
            Err(x) => x.to_string(),
        }
    }

    fn ders_komutu(&self, e: &Arc<Engine>, arg: &str) -> String {
        let d = self.ders.clone();
        match guvenlik::fold(arg).as_str() {
            "bitir" | "bitti" | "dur" => {
                self.ui.say("Ders dinleme bitiyor, not hazırlanıyor…");
                self.sorarak(e, "ders-bitir", move |sor, iptal, durum| {
                    durum("Kalan ses yazıya dökülüyor…");
                    d.bitir(sor, iptal, durum).unwrap_or_else(|x| x)
                })
            }
            "iptal" => {
                if !d.aktif_mi() {
                    return "Süren ders dinleme yok.".into();
                }
                let ui = self.ui.clone();
                let _ = baslat("ders-iptal", move || {
                    d.iptal();
                    ui.notify("Ders dinleme durduruldu; not çıkarılmadı.");
                });
                String::new()
            }
            "" if d.aktif_mi() => "Ders dinleniyor. Bitirip not çıkarmak için `/ders bitir`, vazgeçmek için `/ders iptal`.".into(),
            _ => {
                let kasa = crate::kasa::kasa_koku(Ayarlar::yukle().kasa_klasoru.as_deref()).ok();
                let ui = self.ui.clone();
                d.baslat(kasa, (!arg.is_empty()).then_some(arg), Arc::new(move |s: &str| ui.notify(s))).unwrap_or_else(|x| x)
            }
        }
    }

    /// Modele aracsiz soran isi arka planda yurutur; donen metin bildirilir.
    fn sorarak(
        &self,
        e: &Arc<Engine>,
        ad: &str,
        f: impl FnOnce(Sor, &dyn Fn() -> bool, &dyn Fn(&str)) -> String + Send + 'static,
    ) -> String {
        if self.stop.state() == GuardState::Stopped {
            return DURDU.into();
        }
        let (e, ui, stop) = (e.clone(), self.ui.clone(), self.stop.alt());
        match baslat(ad, move || {
            let m = f(&|i| model::duz_sor(&e, &stop, i), &|| stop.state() == GuardState::Stopped, &|s| ui.say(s));
            ui.notify(&m);
        }) {
            Ok(()) => String::new(),
            Err(x) => x.to_string(),
        }
    }

    fn calistir(&mut self, e: &Engine, p: Parsed) -> Result<String> {
        match p {
            Parsed::Stop => {
                self.stop.stop();
                self.numaralari_kaldir();
                Ok("Durduruldu.".into())
            }
            Parsed::HideNumbers => {
                self.numaralari_kaldir();
                Ok("Numaralar kapatıldı.".into())
            }
            Parsed::ShowNumbers => {
                let o = self.bak(e)?;
                self.ui.show_numbers(&o.elements);
                self.numarali = Some(o.id);
                Ok(format!("{} öğe numaralandı.", o.elements.len()))
            }
            Parsed::ClickNamed(ad) => {
                let o = self.bak(e)?;
                let bulunan = adla_bul(&o.elements, &ad);
                match bulunan.as_slice() {
                    [] => Ok(format!("\"{ad}\" bulunamadı.")),
                    [no] => {
                        self.kayit = None;
                        self.eyle(e, o.id, vec![Action::ClickElement { no: *no, button: Button::Left, count: 1 }])
                    }
                    cok => {
                        let secilen: Vec<Element> =
                            o.elements.iter().filter(|x| cok.contains(&x.no)).cloned().collect();
                        self.ui.show_numbers(&secilen);
                        self.numarali = Some(o.id);
                        Ok(format!("{} eşleşme var; numarasını söyle.", cok.len()))
                    }
                }
            }
            Parsed::Actions(a) => {
                let numarayla = a.iter().any(|x| matches!(x, Action::ClickElement { .. } | Action::SetText { .. }));
                let id = match (numarayla, self.numarali) {
                    (true, None) => return Ok("Önce \"numaraları göster\" de.".into()),
                    (true, Some(id)) => {
                        self.one_birak()?;
                        id
                    }
                    (false, _) => self.bak(e)?.id,
                };
                if numarayla {
                    self.kayit = None;
                } else if let Some(k) = &mut self.kayit {
                    k.extend(a.iter().cloned());
                }
                self.eyle(e, id, a)
            }
            Parsed::SaveWorkflow(ad) => {
                let adimlar = self.kayit.replace(Vec::new());
                match adimlar {
                    None => Ok("Öğeye tıklanan adımlar akışa kaydedilemiyor.".into()),
                    Some(a) if a.is_empty() => Ok("Kaydedilecek komut yok.".into()),
                    Some(a) => {
                        let n = a.len();
                        akislar()?.save(&ad, a).map_err(os)?;
                        Ok(format!("\"{ad}\" kaydedildi ({n} adım)."))
                    }
                }
            }
            Parsed::RunWorkflow(ad) => match akislar()?.get(&ad).map(<[Action]>::to_vec) {
                None => Ok(format!("\"{ad}\" adında akış yok.")),
                Some(a) => {
                    let id = self.bak(e)?.id;
                    self.eyle(e, id, a)
                }
            },
            Parsed::ListWorkflows => {
                let adlar = akislar()?.names().join(", ");
                Ok(if adlar.is_empty() { "Kayıtlı akış yok.".into() } else { adlar })
            }
            Parsed::NotInstant => Ok(String::new()),
        }
    }

    /// Aninda yonlendirme: calisan gorev varsa kesip yeni istege gecer.
    /// Some: yeni is baslayamaz, neden.
    fn yol_ac(&mut self) -> Option<String> {
        if self.mesgul.load(Ordering::SeqCst) {
            self.ui.say("Yeni yöne geçiliyor…");
            self.gorev.stop();
            let bas = Instant::now();
            while self.mesgul.load(Ordering::SeqCst) && bas.elapsed() < Duration::from_secs(3) {
                std::thread::sleep(Duration::from_millis(5));
            }
            if self.mesgul.load(Ordering::SeqCst) {
                return Some(MESGUL.into());
            }
        }
        // Kesilen is o sirada dokunus yuzunden de birakilmis olabilir.
        self.sakli.yeni_is(self.zamanlanmis);
        (self.stop.state() == GuardState::Stopped).then(|| DURDU.into())
    }

    /// Deneme, gosterme ve arka plan kiplerinde is modele kalir.
    fn modelsiz_olur(&self, e: &Engine) -> bool {
        self.stop.state() == GuardState::Ready && e.mode() == Mode::Drive
    }

    /// Yeni gorevin belirteci ve arka planda gerekenler; `Birak` dusunce is biter.
    fn gorev_ac(&mut self, sesli: bool) -> (Yurutucu, Birak) {
        self.numaralari_kaldir();
        self.kayit = None;
        // Onde pencere yoksa model masaustunden baslar.
        let _ = self.one_birak();
        *kilit(&self.suren) = None;
        self.mesgul.store(true, Ordering::SeqCst);
        self.gorev = self.stop.alt();
        let y = Yurutucu {
            ui: self.ui.clone(),
            stop: self.gorev.clone(),
            genel: self.stop.clone(),
            yarim: self.yarim.clone(),
            isler: self.isler.clone(),
            havuz: self.havuz.clone(),
            sohbet: self.sohbet.clone(),
            zamanli: self.zamanlanmis,
            sesli,
            sakli: self.sakli.clone(),
            ek: self.ek.clone(),
            yapilan: None,
            teyit: false,
            cevaplanan: None,
            agiz: self.ses.as_ref().map(|s| s.agiz.clone()),
            suren: self.suren.clone(),
        };
        (y, Birak(self.mesgul.clone(), self.suren.clone(), self.gorev.clone()))
    }

    /// Kalibi net mesaji ya da yaziyi modelsiz yapar; dogrulayamazsa hicbir sey yazmadan modele birakir.
    fn hazir_is(&mut self, e: &Arc<Engine>, metin: &str, is: crate::hazir::Is, sesli: bool) -> String {
        if let Some(m) = self.yol_ac() {
            return m;
        }
        if matches!(is, crate::hazir::Is::TamEkran(_) | crate::hazir::Is::Dokun(..) | crate::hazir::Is::VideoTusu(..)) {
            return self.tam_ekran(e, metin, is, sesli);
        }
        if !self.zamanlanmis {
            *kilit(&self.yarim) = None;
        }
        let (e, istek, sohbet, sakli, zamanli) = (e.clone(), metin.to_string(), self.sohbet.clone(), self.sakli.clone(), self.zamanlanmis);
        let genel = self.stop.clone();
        let sonuc = self.uzun_is("hazir", move |stop, durum| {
            devam::hazir_bekle(stop, ELINI_CEK);
            let bas = Instant::now();
            let (r, kesildi) = hazir_yap(&e, stop, &is, durum);
            let r = r.map(|s| match s {
                crate::hazir::Son::Bitti(m) | crate::hazir::Son::Modele(m) => m,
            });
            if r.is_err() && kesildi {
                let m = sakli.kesildi(Yarim { istek: istek.clone(), sesli, kalan: Kalan::Hazir(is) }, zamanli);
                crate::gecmis::kaydet("hazir", &istek, m, bas.elapsed(), &[]);
                return Err(m.into());
            }
            if r.is_err() && yerini_aldi(stop, &genel) {
                crate::gecmis::kaydet("hazir", &istek, "Yeni isteğe geçildi.", bas.elapsed(), &[]);
                return r;
            }
            yol_yaz(if r.is_ok() { "hazir" } else { "hazir-hata" });
            let m = r.as_ref().unwrap_or_else(|x| x);
            crate::gecmis::kaydet("hazir", &istek, m, bas.elapsed(), &[]);
            // "ikincisini ac" gibi devam istekleri icin.
            kilit(&sohbet).ekle(&istek, m);
            r
        });
        self.suren_yaz(metin, None, Seviye::Zor, karar::Ekran::Liste, MODELSIZ_IZ, false);
        // Is bu arada bittiyse kaydi kalmasin.
        if !self.mesgul.load(Ordering::SeqCst) {
            *kilit(&self.suren) = None;
        }
        sonuc
    }

    /// Ondeki pencereye yapilir; pencere taninmazsa ya da tus ise yaramazsa istek modele gecer.
    fn tam_ekran(&mut self, e: &Arc<Engine>, metin: &str, is: crate::hazir::Is, sesli: bool) -> String {
        use crate::hazir::Son as Hazir;
        if !self.zamanlanmis {
            *kilit(&self.yarim) = None;
        }
        let (y, bitir) = self.gorev_ac(sesli);
        self.suren_yaz(metin, None, Seviye::Zor, karar::Ekran::Liste, MODELSIZ_IZ, false);
        let (e, istek) = (e.clone(), metin.to_string());
        let sonuc = baslat("tam-ekran", move || {
            devam::hazir_bekle(&y.stop, ELINI_CEK);
            let bas = Instant::now();
            let (r, kesildi) = hazir_yap(&e, &y.stop, &is, &|m| y.ui.say(m));
            let bitti = matches!(r, Ok(Hazir::Bitti(_)));
            let m = match r {
                _ if kesildi => {
                    y.sakli.kesildi(Yarim { istek: istek.clone(), sesli, kalan: hazir_kalani(is, &r, &istek) }, y.zamanli).into()
                }
                _ if !bitti && y.stop.state() == GuardState::Stopped => {
                    if y.genel.state() != GuardState::Stopped {
                        return crate::gecmis::kaydet("hazir", &istek, "Yeni isteğe geçildi.", bas.elapsed(), &[]);
                    }
                    DURDU.into()
                }
                Ok(Hazir::Modele(bilgi)) => {
                    yol_yaz("hazir-devir");
                    if !bilgi.is_empty() {
                        y.ui.say("Doğrudan yapamadım, modele geçiyor…");
                    }
                    let (seviye, ekran) = match sorusuz(karar_ver(&istek)) {
                        Karar::Model { seviye, ekran, .. } => (seviye, ekran),
                        Karar::Sor(_) => (Seviye::Zor, karar::Ekran::Liste),
                    };
                    return y.model(&e, istek, None, seviye, ekran, Some(bilgi).filter(|b| !b.is_empty()), bitir);
                }
                Ok(Hazir::Bitti(m)) | Err(m) => m,
            };
            yol_yaz(if bitti { "hazir" } else { "hazir-hata" });
            kilit(&y.sohbet).ekle(&istek, &m);
            crate::gecmis::kaydet("hazir", &istek, &m, bas.elapsed(), &[]);
            y.ui.notify(&m);
            drop(bitir);
        });
        sonuc.map_or_else(|x| x.to_string(), |_| String::new())
    }

    /// `asama`: yarida kalmis mesajin durumu. `teyit`: is modele kalirsa gonderim ayrica sorulsun.
    fn mesajla(&mut self, e: &Arc<Engine>, metin: &str, is: crate::mesaj::Is, sesli: bool, asama: Asama, teyit: bool) -> String {
        if let Some(m) = self.yol_ac() {
            return m;
        }
        if !self.zamanlanmis {
            *kilit(&self.yarim) = None;
        }
        let (mut y, bitir) = self.gorev_ac(sesli);
        y.teyit = teyit;
        self.suren_yaz(metin, None, Seviye::Zor, karar::Ekran::Liste, MODELSIZ_IZ, teyit);
        let (e, istek, soru, dogru_mu) = (e.clone(), metin.to_string(), self.mesaj_sorusu.clone(), self.teyit.clone());
        let sonuc = baslat("mesaj", move || {
            use crate::mesaj::Sonuc;
            devam::hazir_bekle(&y.stop, ELINI_CEK);
            let bas = Instant::now();
            let son = crate::mesaj::surdurerek_yap(&e, &y.stop, &is, asama, Default::default(), &|m| y.ui.say(m));
            yol_yaz(match &son {
                Sonuc::Bitti(_) => "modelsiz",
                Sonuc::Sor { .. } => "modelsiz-soru",
                Sonuc::Modele(_) => "modelsiz-devir",
                Sonuc::Durduruldu => "modelsiz-durdu",
                Sonuc::Kesildi(..) => "modelsiz-kesildi",
                Sonuc::Teyit(_) => "modelsiz-teyit",
            });
            let m = match son {
                Sonuc::Bitti(m) => m,
                Sonuc::Sor { soru: m, adaylar } => {
                    if !y.zamanli {
                        if adaylar.is_empty() {
                            *kilit(&y.yarim) = Some(AcikSoru::yeni(istek.clone(), &m, None));
                        } else {
                            *kilit(&soru) = Some(MesajSorusu { is, adaylar, zaman: Instant::now() });
                        }
                    }
                    m
                }
                Sonuc::Teyit(m) => {
                    if !y.zamanli {
                        *kilit(&dogru_mu) = Some((is, Instant::now()));
                    }
                    m
                }
                Sonuc::Kesildi(asama, kalan) => {
                    let durdum = y.sakli.kesildi(Yarim { istek: istek.clone(), sesli: y.sesli, kalan: Kalan::Mesaj { is, asama, teyit } }, y.zamanli);
                    let m = format!("{durdum} {kalan}");
                    crate::gecmis::kaydet("mesaj", &istek, &m, bas.elapsed(), &[]);
                    y.ui.notify(&m);
                    return;
                }
                Sonuc::Durduruldu if y.genel.state() != GuardState::Stopped => {
                    crate::gecmis::kaydet("mesaj", &istek, "Yeni isteğe geçildi.", bas.elapsed(), &[]);
                    return;
                }
                Sonuc::Durduruldu => DURDU.into(),
                Sonuc::Modele(bilgi) => {
                    y.ui.say("Doğrudan yapamadım, modele geçiyor…");
                    let (seviye, ekran) = match sorusuz(karar_ver(&istek)) {
                        Karar::Model { seviye, ekran, .. } => (seviye, ekran),
                        Karar::Sor(_) => (Seviye::Zor, karar::Ekran::Liste),
                    };
                    return y.model(&e, istek, None, seviye, ekran, Some(bilgi), bitir);
                }
            };
            kilit(&y.sohbet).ekle(&istek, &m);
            crate::gecmis::kaydet("mesaj", &istek, &m, bas.elapsed(), &[]);
            y.ui.notify(&m);
            drop(bitir);
        });
        sonuc.map_or_else(|x| x.to_string(), |_| String::new())
    }

    fn modele(&mut self, e: &Arc<Engine>, metin: &str, saglayici: Option<Saglayici>, sesli: bool) -> String {
        if metin.trim().is_empty() {
            return "Ne yapmamı istersin?".into();
        }
        if let Some(m) = self.yol_ac() {
            return m;
        }
        let zamanli = self.zamanlanmis;
        let onceki = if zamanli { None } else { kilit(&self.yarim).take().filter(|s| s.cevabi_mi(metin) && !bagimsiz_komut_mu(metin)) };
        // Soruya "Ne?" denirse soru yinelenir.
        if let Some(s) = onceki.as_ref().filter(|_| karar::bos_soz(metin)) {
            let soru = s.soru.clone();
            *kilit(&self.yarim) = onceki;
            return soru;
        }
        if onceki.is_some() && crate::soru::vazgec_mi(metin) {
            *kilit(&self.ek) = None;
            return "Tamam, bıraktım.".into();
        }
        if onceki.as_ref().is_some_and(|s| s.reddi_mi(metin)) {
            return "Tamam.".into();
        }
        if onceki.is_none() && !zamanli && crate::soru::kesin_mi(metin) {
            if crate::soru::kapatir_mi(metin) {
                return "Tamam.".into();
            }
            if kilit(&self.sohbet).adet() == 0 {
                return "Bunun hangi sorunun cevabı olduğunu bilemedim; ne yapmamı istediğini baştan söyler misin?".into();
            }
        }
        // Sorusu saklanmamis "evet"i model sohbet gecmisinden baglar.
        let (istek, karar) = if zamanli || onceki.is_none() && crate::soru::kesin_mi(metin) {
            (metin.to_string(), sorusuz(karar_ver(metin)))
        } else {
            tamamla(onceki.as_ref().map(|s| s.istek.clone()), metin)
        };
        let ek = if zamanli { None } else { kilit(&self.ek).take().filter(|e| e.uyar(&istek)) }.unwrap_or_default();
        let teyit = ek.teyit || sesli && !emin::emin_mi(self.duyma.as_deref().map(emin::en_zayif), metin);
        if let Some(k) = veri_klasoru() {
            karar_yaz(&k.join("kararlar.jsonl"), &istek, &karar, model::secilen(saglayici, &karar).as_deref());
        }
        match karar {
            // "Tamam, yapmıyorum.": cevap beklenmez.
            Karar::Sor(cevap) if !cevap.ends_with('?') => cevap.into(),
            Karar::Sor(soru) => {
                *kilit(&self.ek) = Some(devam::Ek { istek: istek.clone(), yapilan: ek.yapilan, teyit });
                *kilit(&self.yarim) = Some(AcikSoru::yeni(istek, soru, None));
                soru.into()
            }
            Karar::Model { seviye, ekran, .. } => {
                let (mut y, bitir) = self.gorev_ac(sesli);
                (y.yapilan, y.teyit) = (ek.yapilan, teyit);
                // Ad ekranda aynen yaziyorsa model beklenmez. Acik soruya verilen cevap ve emin olunmayan soz modele gider.
                let dokun = crate::hazir::dokunma_sozu(metin)
                    .filter(|_| onceki.is_none() && !zamanli && !teyit && saglayici.is_none() && y.yapilan.is_none() && self.modelsiz_olur(e));
                // Daha once ayni sozle yapilmis is, adimlari tutuyorsa modelsiz yinelenir.
                let hatirlanan = if onceki.is_none() && !zamanli && !teyit && saglayici.is_none() && y.yapilan.is_none() && self.modelsiz_olur(e) {
                    crate::hatirla::bul(metin)
                } else {
                    vec![]
                };
                let mut iz = y.yapilan.clone().unwrap_or_default();
                if dokun.is_some() || !hatirlanan.is_empty() {
                    iz.push_str(MODELSIZ_IZ);
                }
                self.suren_yaz(&istek, saglayici, seviye, ekran, &iz, teyit);
                y.cevaplanan = onceki.map(|s| (s, metin.to_string()));
                // Is hemen bitebilir: ileti cevabin ustune yazilmasin diye once soylenir.
                self.ui.say(if seviye == Seviye::Kolay { "Hızlı modele verildi." } else { "Güçlü modele verildi." });
                let e = e.clone();
                let is = baslat("gorev", move || {
                    if !hatirlanan.is_empty() {
                        let on = onden_ac(&e, &y.stop, &istek, &|m| y.ui.say(m));
                        match y.hatirla(&e, &istek, &hatirlanan, seviye) {
                            Dokunus::Bitti => return drop(bitir),
                            Dokunus::Modele(b) if !b.is_empty() => {
                                let b = [on.unwrap_or_default(), b].join(" ").trim().to_string();
                                return y.model(&e, istek, saglayici, seviye, ekran, Some(b), bitir);
                            }
                            Dokunus::Modele(_) => {}
                        }
                    }
                    let bilgi = match dokun.map(|is| y.dokun(&e, &istek, is)) {
                        Some(Dokunus::Bitti) => return drop(bitir),
                        Some(Dokunus::Modele(b)) if !b.is_empty() => Some(b),
                        _ => onden_ac(&e, &y.stop, &istek, &|m| y.ui.say(m)),
                    };
                    y.model(&e, istek, saglayici, seviye, ekran, bilgi, bitir);
                });
                is.map_or_else(|x| x.to_string(), |_| String::new())
            }
        }
    }

    /// Cubuk ekranda gorunur kalirken odagi onceki pencereye birakir.
    fn one_birak(&self) -> Result<()> {
        self.ui.yield_focus();
        let bitis = Instant::now() + Duration::from_millis(350);
        while Instant::now() < bitis {
            if self.desktop.foreground()?.is_some_and(|w| w.pid != std::process::id()) {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        Err(Error::NotFound("önde başka bir pencere yok".into()))
    }

    fn bak(&self, e: &Engine) -> Result<motor::Observation> {
        self.one_birak()?;
        e.observe(&ObserveOptions { image: false, ..ObserveOptions::default() })
    }

    fn eyle(&mut self, e: &Engine, id: u64, a: Vec<Action>) -> Result<String> {
        let bas = Instant::now();
        self.numaralari_kaldir();
        let yedek = a.clone();
        let sonuc = e.act_with(Some(id), a, &ActOptions { image: false, ..ActOptions::default() });
        let sorun = sonuc.steps.iter().find(|s| !matches!(s.status, StepStatus::Done));
        let ozet = sorun.map_or_else(|| "Tamam.".into(), |s| s.message.clone());
        crate::gecmis::kaydet("aninda", &self.istek, &ozet, bas.elapsed(), &yedek);
        Ok(ozet)
    }

    fn numaralari_kaldir(&mut self) {
        if self.numarali.take().is_some() {
            self.ui.hide_numbers();
        }
    }
}

/// Gorev durduruldu ama Ajan durdurulmadi: kullanici yeni bir ise gecti.
fn yerini_aldi(gorev: &StopToken, genel: &StopToken) -> bool {
    gorev.state() == GuardState::Stopped && genel.state() != GuardState::Stopped
}

/// `/duzenle sor <klasör>`daki klasor.
fn sorulan_klasor(kok: &str, arg: &str) -> Option<String> {
    let (ilk, ad) = arg.split_once(char::is_whitespace)?;
    (kok == "/duzenle" && fold(ilk) == "sor").then(|| ad.trim().to_string())
}

const DURDU: &str = "Durduruldu. Devam etmek için tepsi menüsünü kullan.";
const MESGUL: &str = "Önceki iş sürüyor. Durdurmak için iki kez Esc'ye bas.";

/// Ses tanima adi bozunca sorulan soru: hangi is, hangi adaylar.
struct MesajSorusu {
    is: crate::mesaj::Is,
    adaylar: Vec<String>,
    zaman: Instant,
}
const MESAJ_SORU_SURESI: Duration = Duration::from_secs(45);
/// "Devam et" yazildiktan sonra duraklamanin kalkmasi icin.
const ELINI_CEK: Duration = Duration::from_secs(3);

/// Some(Some): secilen kisiyle yapilacak is, Some(None): vazgecildi, None: cevap degil.
fn mesaj_cevabi(s: MesajSorusu, cevap: &str) -> Option<Option<crate::mesaj::Is>> {
    let c = fold(cevap);
    let c = c.trim_matches(|x: char| !x.is_alphanumeric());
    if matches!(c, "hayir" | "yok" | "vazgec" | "iptal" | "bosver" | "istemiyorum" | "hayir degil") {
        return Some(None);
    }
    let evet = matches!(c, "evet" | "evet o" | "he" | "aynen" | "aynen o" | "dogru" | "tamam" | "o" | "evet ona");
    let mut uyan = s.adaylar.iter().filter(|a| {
        let a = fold(a);
        c == a || c.strip_prefix("evet ") == Some(&a) || c.strip_prefix(&a).is_some_and(|e| matches!(e.trim_start_matches('\''), "e" | "a" | "ye" | "ya"))
    });
    let ad = match (evet, s.adaylar.as_slice()) {
        (true, [bir]) => bir,
        // Birden cok aday varken "evet" kimi sectigini soylemez.
        (true, _) => return None,
        _ => uyan.next()?,
    };
    Some(Some(crate::mesaj::Is { hedef: crate::mesaj::Hedef::WhatsApp(ad.clone()), ..s.is }))
}

/// Kullanici tusla konusurken adi gecen, penceresi olmayan uygulamayi acmaya baslar; istek bitince olagan yol surer.
fn konusurken_ac(e: &Weak<Engine>, stop: &StopToken, mesgul: &AtomicBool, ad: &'static str, gecerli: impl Fn() -> bool) {
    let Some(e) = e.upgrade() else { return };
    let uygun = || !crate::canli::ogretmen() && gecerli() && stop.state() == GuardState::Ready
        && !mesgul.load(Ordering::SeqCst) && e.mode() == Mode::Drive && e.status().only_app.is_none();
    if !uygun() || !Ayarlar::yukle().konusurken_ac {
        return;
    }
    let exe = crate::pencere_duzen::exeler(ad);
    let kapali = e.windows().is_ok_and(|v| !v.iter().any(|w| exe.contains(&w.exe.as_str())));
    if kapali && uygun() && crate::aninda::acmaya_basla(ad) {
        yol_yaz("konusurken");
    }
}

/// Cumlede acilacak bilinen uygulama netse modeli beklemeden one getirir; istem icin bilgi doner.
fn onden_ac(e: &Engine, stop: &StopToken, istek: &str, durum: &dyn Fn(&str)) -> Option<String> {
    if stop.state() != GuardState::Ready || e.mode() != Mode::Drive {
        return None;
    }
    let ad = crate::aninda::onden_acilacak(istek)?;
    durum(&format!("{ad} açılıyor…"));
    crate::mesaj::iptalli(stop, |c| crate::mesaj::one_getir(e, ad, c)).ok()?;
    yol_yaz("onden");
    Some(format!("{ad} Ajan tarafından açıldı ve öne getirildi; yeniden açma, içinden devam et."))
}

/// Model isinin arka planda yurumesi icin gerekenler.
struct Yurutucu {
    ui: Ui,
    stop: StopToken,
    genel: StopToken,
    yarim: Arc<Mutex<Option<AcikSoru>>>,
    isler: Sender<(String, bool)>,
    havuz: Arc<model::Havuz>,
    sohbet: Arc<Mutex<crate::sohbet::Sohbet>>,
    zamanli: bool,
    sesli: bool,
    sakli: Sakli,
    ek: Arc<Mutex<Option<devam::Ek>>>,
    /// Surdurulen isin onceki adimlari.
    yapilan: Option<String>,
    teyit: bool,
    /// Bu istek hangi soruya verilen cevapla tamamlandi?
    cevaplanan: Option<(AcikSoru, String)>,
    agiz: Option<Arc<crate::agiz::Agiz>>,
    suren: SurenYeri,
}
impl Yurutucu {
    #[allow(clippy::too_many_arguments)]
    /// Kayitli adimlari yineler. Hicbir adim gitmediyse model isi bastan yapar.
    fn hatirla(&self, e: &Engine, istek: &str, adaylar: &[crate::hatirla::Is], seviye: Seviye) -> Dokunus {
        use crate::hatirla::Son as H;
        devam::hazir_bekle(&self.stop, ELINI_CEK);
        let (bas, once) = (Instant::now(), self.stop.epoch());
        let esc = self.stop.esc_sayisi();
        let (r, dokundu) = crate::hatirla::yinele(e, &self.stop, adaylar);
        let bitti = matches!(r, Ok(H::Bitti(_)));
        let m = match r {
            // Kullanici elini cekti: kalani, yapilani bilen model surdurur.
            _ if !bitti && !matches!(r, Err(Error::Denied)) && devam::araya_girdi(&self.stop, once) && self.stop.el_bekle(esc, devam::EL_SINIRI, || false) => {
                yol_yaz("hatirla-devir");
                return Dokunus::Modele(if dokundu { crate::hatirla::YAPILDI.into() } else { String::new() });
            }
            _ if !bitti && devam::araya_girdi(&self.stop, once) => {
                let adimlar = if dokundu { format!("- {}\n", crate::hatirla::YAPILDI) } else { String::new() };
                let kalan = Kalan::Model { saglayici: None, seviye, ekran: karar::Ekran::Liste, adimlar, teyit: false };
                self.sakli.kesildi(Yarim { istek: istek.into(), sesli: self.sesli, kalan }, self.zamanli).into()
            }
            _ if !bitti && self.stop.state() == GuardState::Stopped => {
                if self.genel.state() != GuardState::Stopped {
                    crate::gecmis::kaydet("hatirla", istek, "Yeni isteğe geçildi.", bas.elapsed(), &[]);
                    return Dokunus::Bitti;
                }
                DURDU.to_string()
            }
            Ok(H::Bitti(m)) => m,
            // Reddedilen is modele verilip yeniden sorulmaz.
            Err(Error::Denied) => "Onay vermedin; işi burada bıraktım.".into(),
            Ok(H::Modele) | Err(_) => {
                yol_yaz("hatirla-devir");
                return Dokunus::Modele(if dokundu { crate::hatirla::YAPILDI.into() } else { String::new() });
            }
        };
        yol_yaz(if bitti { "hatirla" } else { "hatirla-hata" });
        kilit(&self.sohbet).ekle(istek, &m);
        crate::gecmis::kaydet("hatirla", istek, &m, bas.elapsed(), &[]);
        self.ui.notify(&m);
        Dokunus::Bitti
    }

    /// Ondeki pencerede adi yazan ogeyi modelsiz acmayi dener.
    fn dokun(&self, e: &Engine, istek: &str, is: crate::hazir::Is) -> Dokunus {
        use crate::hazir::Son as Hazir;
        devam::hazir_bekle(&self.stop, ELINI_CEK);
        let bas = Instant::now();
        let (r, kesildi) = hazir_yap(e, &self.stop, &is, &|m| self.ui.say(m));
        let bitti = matches!(r, Ok(Hazir::Bitti(_)));
        let m = match r {
            _ if kesildi => {
                self.sakli.kesildi(Yarim { istek: istek.into(), sesli: self.sesli, kalan: hazir_kalani(is, &r, istek) }, self.zamanli).into()
            }
            _ if !bitti && self.stop.state() == GuardState::Stopped => {
                if self.genel.state() != GuardState::Stopped {
                    crate::gecmis::kaydet("hazir", istek, "Yeni isteğe geçildi.", bas.elapsed(), &[]);
                    return Dokunus::Bitti;
                }
                DURDU.to_string()
            }
            Ok(Hazir::Modele(b)) => return Dokunus::Modele(b),
            Ok(Hazir::Bitti(m)) | Err(m) => m,
        };
        yol_yaz(if bitti { "hazir" } else { "hazir-hata" });
        kilit(&self.sohbet).ekle(istek, &m);
        crate::gecmis::kaydet("hazir", istek, &m, bas.elapsed(), &[]);
        self.ui.notify(&m);
        Dokunus::Bitti
    }

    fn model(self, e: &Arc<Engine>, istek: String, saglayici: Option<Saglayici>, seviye: Seviye, ekran: karar::Ekran, bilgi: Option<String>, bitir: Birak) {
        let Yurutucu { ui, stop, genel, yarim, isler, havuz, sohbet, zamanli, sesli, sakli, ek, yapilan, teyit, cevaplanan, agiz, suren } = self;
        let ekran = ogretmen_ekrani(ekran, crate::canli::ogretmen());
        let mut gecmis = kilit(&sohbet).baglam_metni();
        if let Some((s, c)) = &cevaplanan {
            gecmis.push_str(&s.istem_notu(c));
        }
        let g = Gorev { istek, gecmis, saglayici, seviye, ekran, akan: true, sesli, bilgi, yapilan, teyit, agiz: agiz.as_ref().filter(|_| !zamanli).and_then(|a| a.tur(ui.soylendi())).map(Arc::new) };
        let bas = Instant::now();
        if !zamanli {
            let mut adimlar = g.yapilan.clone().unwrap_or_default();
            if let Some(b) = &g.bilgi {
                adimlar.push_str(&format!("- {}\n", b.replace('\n', " ")));
            }
            *kilit(&suren) = Some(Suren { istek: g.istek.clone(), saglayici, seviye, ekran, adimlar, teyit });
        }
        let izli = std::cell::Cell::new(false);
        let son = model::yurut_havuzla(&havuz, e, &stop, &g, &|m| {
            if let (Some(adim), Some(s)) = (canli_adim(m), kilit(&suren).as_mut()) {
                s.adimlar = devam::iz_birlestir(&s.adimlar, &adim);
                izli.set(true);
            }
            ui.say(m)
        });
        // Bazi saglayicilar adimin adini bildirmez.
        if son == Son::Durduruldu && !izli.get() && e.kanit().arac > 0 {
            if let Some(s) = kilit(&suren).as_mut() {
                s.adimlar = devam::iz_birlestir(&s.adimlar, MODEL_IZ);
            }
        }
        // Tam kesilirken biten is duzeltmeyle yeniden baslamasin.
        if matches!(son, Son::Tamam(_) | Son::Soru(_) | Son::Komut { .. }) {
            *kilit(&suren) = None;
        }
        if let Some(k) = veri_klasoru() {
            sonuc_yaz(&k.join("kararlar.jsonl"), &son, bas.elapsed());
        }
        // Yeni istek yuzunden kesildi: eski isin iletisi yenisinin ustune yazilmasin.
        if son == Son::Durduruldu && genel.state() != GuardState::Stopped {
            crate::gecmis::kaydet("model", &g.istek, "Yeni isteğe geçildi.", bas.elapsed(), &[]);
            return;
        }
        if let Son::Kesildi(iz) = &son {
            let adimlar = devam::iz_birlestir(g.yapilan.as_deref().unwrap_or_default(), iz);
            let kalan = Kalan::Model { saglayici, seviye, ekran, adimlar, teyit };
            let m = sakli.kesildi(Yarim { istek: g.istek.clone(), sesli, kalan }, zamanli);
            crate::gecmis::kaydet("model", &g.istek, m, bas.elapsed(), &[]);
            ui.notify(m);
            return;
        }
        if let Son::Komut { komut, aracli } = &son {
            // Ekran metni istemin icindeyse dosyaya dokunan komut oradaki yazidan gelmis olabilir.
            let ekrandan = matches!(g.ekran, karar::Ekran::Liste)
                && ["/toplu", "/duzenle", "/bakim", "/duzelt"].contains(&komut.split_whitespace().next().unwrap_or_default());
            let m = match ozellik_onayi(&ui, &stop, komut, &g.istek, *aracli || ekrandan) {
                Ok(()) => {
                    kilit(&sohbet).ekle(&g.istek, &format!("Ajan özelliği başlatıldı: {komut}"));
                    ui.say(&format!("Anladığım: `{komut}`"));
                    if let Some(a) = agiz.as_ref().filter(|_| !zamanli) {
                        a.devret(ui.soylendi());
                    }
                    // Komut sirada beklerken bu gorev suruyor gorunmesin.
                    drop(bitir);
                    // Zamanli isin sectigi ozellik de zamanlidir.
                    let _ = isler.send((if zamanli { format!("{ZAMANLI} {komut}") } else { komut.clone() }, false));
                    return;
                }
                Err(m) => m,
            };
            ui.notify(m);
            return;
        }
        let temiz = !matches!(son, Son::Durduruldu | Son::Kesildi(_) | Son::Olmadi(_));
        let hatirlanir = temiz && !zamanli && !g.teyit && g.yapilan.is_none() && cevaplanan.is_none() && !g.bilgi.as_deref().is_some_and(|b| b.contains(crate::hatirla::YAPILDI));
        let iz = matches!(son, Son::Tamam(_)).then(|| e.gorev_izi()).flatten().filter(|_| hatirlanir && e.mode() == Mode::Drive);
        let (metin, soru) = cevap(e, son);
        // Model soruyu `SORU:` demeden de sorabiliyor: "… açayım mı?"
        let sorulan = crate::soru::sorusu(&metin).filter(|_| !soru && temiz).map(String::from);
        let gevsek = sorulan.is_some();
        let soru = soru || gevsek;
        if let Some(iz) = iz.filter(|i| !soru && i.bitince.trim() == metin.trim() && !crate::ogrenilen::duzeltti()) {
            crate::hatirla::kaydet(&g.istek, &iz);
        }
        let metin = crate::ogrenilen::cevaptan(&g.istek, metin, sesli && temiz && !soru && e.mode() == Mode::Drive);
        if let Some(a) = &g.agiz {
            a.bitti(&metin);
        }
        if temiz && !crate::sohbet::kirli_cevap_mi(&metin) {
            kilit(&sohbet).ekle(&g.istek, &metin);
        }
        crate::gecmis::kaydet("model", &g.istek, &metin, bas.elapsed(), &[]);
        if soru && !zamanli {
            // Is yapildiktan sonra sorulduysa "evet" onu yinelemesin: istek artik yalniz sorulan seydir, gonderilmis olan da hatirlanir.
            let (istek, yapilan) = match sorulan {
                Some(s) if e.kanit().arac > 0 => (s, Some(devam::SORULDU.to_string())),
                _ => (g.istek, g.yapilan),
            };
            *kilit(&ek) = Some(devam::Ek { istek: istek.clone(), yapilan, teyit });
            *kilit(&yarim) = Some(AcikSoru::yeni(istek, &metin, cevaplanan.as_ref().map(|(s, _)| s)).gevsek(gevsek));
        }
        ui.notify(&metin);
        drop(bitir);
    }
}

/// Tiklama gittiyse "devam et" onu yinelemesin: isi, yapilani bilen model surdurur.
fn hazir_kalani(is: crate::hazir::Is, r: &std::result::Result<crate::hazir::Son, String>, istek: &str) -> Kalan {
    match (&is, r) {
        (crate::hazir::Is::Dokun(..), Ok(crate::hazir::Son::Modele(b))) if !b.is_empty() => {
            let seviye = match sorusuz(karar_ver(istek)) {
                Karar::Model { seviye, .. } => seviye,
                Karar::Sor(_) => Seviye::Zor,
            };
            Kalan::Model { saglayici: None, seviye, ekran: karar::Ekran::Liste, adimlar: format!("- {b}\n"), teyit: false }
        }
        _ => Kalan::Hazir(is),
    }
}

/// Ikinci deger: kullanici dokundugu icin yarida kaldi ve kendiliginden surmedi.
pub(crate) fn hazir_yap(e: &Engine, stop: &StopToken, is: &crate::hazir::Is, durum: &dyn Fn(&str)) -> (std::result::Result<crate::hazir::Son, String>, bool) {
    use crate::hazir::{Is, Son};
    let mut esc = 0;
    let (r, kesildi) = devam::surdurerek(stop, || {
        let once = stop.epoch();
        esc = stop.esc_sayisi();
        let r = crate::hazir::yap(e, stop, is, durum);
        // Onay vermeyen kullaniciya ayni is kendiliginden yeniden sorulmaz.
        let ret = matches!(&r, Err(m) if m.contains(&Error::Denied.to_string()));
        let kesildi = !ret && !matches!(r, Ok(Son::Bitti(_))) && devam::araya_girdi(stop, once);
        // Tek tusluk video isi ve tiklamasi gitmis is bastan yapilmaz.
        let zararsiz = !matches!(is, Is::VideoTusu(..)) && !matches!(&r, Ok(Son::Modele(b)) if !b.is_empty());
        ((r, kesildi), kesildi && zararsiz)
    });
    // Tiklama gittiyse kalani, yapilani bilen modele gecer.
    let modele = kesildi && matches!(&r, Ok(Son::Modele(b)) if !b.is_empty()) && !matches!(is, Is::VideoTusu(..));
    (r, kesildi && !(modele && stop.el_bekle(esc, devam::EL_SINIRI, || false)))
}

enum Dokunus {
    Bitti,
    /// Bos degilse modele verilecek bilgi.
    Modele(String),
}

/// Mesgul bayragi, suren isin kaydi ve isin belirteci.
struct Birak(Arc<AtomicBool>, SurenYeri, StopToken);
impl Drop for Birak {
    fn drop(&mut self) {
        // Kesilen isin kaydi duzeltmeye kalir; kendiliginden bitenin silinir.
        if self.2.state() != GuardState::Stopped {
            *kilit(&self.1) = None;
        }
        self.0.store(false, Ordering::SeqCst);
    }
}

type SurenYeri = Arc<Mutex<Option<Suren>>>;

/// Suren is; adimlarda yazilan metin bulunmaz, diske yazilmaz.
#[derive(Debug, Clone)]
struct Suren {
    istek: String,
    saglayici: Option<Saglayici>,
    seviye: Seviye,
    ekran: karar::Ekran,
    adimlar: String,
    teyit: bool,
}
impl Suren {
    /// Duzeltmeyle birlesen is; kalani, yapilani bilen model surdurur.
    fn duzeltilmis(self, metin: &str, teyit: bool, sesli: bool) -> Yarim {
        let Suren { istek, saglayici, seviye, ekran, adimlar, teyit: eski } = self;
        let ekran = ogretmen_ekrani(ekran, true);
        Yarim {
            istek: format!("{istek}\nKullanıcının iş sürerken verdiği düzeltme (öncekiyle çelişirse bu geçerli, yapılmış adımlar yinelenmez): {}", metin.trim()),
            sesli,
            kalan: Kalan::Model { saglayici, seviye, ekran, adimlar, teyit: eski || teyit },
        }
    }
}

const MODELSIZ_IZ: &str = "- (iş modelsiz başladı; tıklama, yazı ya da mesaj gönderilmiş olabilir, ekrandan doğrula)\n";
const MODEL_IZ: &str = "- (araçlar kullanıldı, ayrıntısı bilinmiyor; ekrandan doğrula)\n";

/// Ogretmen ekrani gormeden anlatmaz.
fn ogretmen_ekrani(ekran: karar::Ekran, ogretmen: bool) -> karar::Ekran {
    if ogretmen && ekran == karar::Ekran::Yok { karar::Ekran::Liste } else { ekran }
}

/// Modelin durum iletisi ekrana dokunan bir adimsa izi. Iletilerde yazilan metin gecmez.
fn canli_adim(m: &str) -> Option<String> {
    const BAKIS: &[&str] = &["Ekrana bakıyor…", "Pencere seçiyor…", "Bekliyor…", "Dosya okuyor…", "Çizimleri temizliyor…"];
    if !m.ends_with('…') || BAKIS.contains(&m) || m.ends_with(" çalışıyor…") || m.ends_with(" okunuyor…") {
        return None;
    }
    let m = m.trim_end_matches('…').replace('<', "‹").replace('\n', " ");
    Some(format!("- {m} → başlatıldı, yapılmış olabilir\n"))
}

/// Cizim nasil biterse bitsin (baslayamasa, cokse de) bayrak iner.
struct CizimBitti(Arc<AtomicBool>);
impl Drop for CizimBitti {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

const CIZIM_BEKLE: Duration = Duration::from_secs(45);

/// Olcu ya da parca ogesi anan soz, suren cizimle ilgilidir.
fn cizim_duzeltmesi(metin: &str) -> bool {
    const KOK: &[&str] = &["kalinli", "delik", "kose", "kenar", "genisli", "yukseklik", "uzunlu", "boyu", "cap", "yaricap", "mm", "milim", "yuvarla", "cep"];
    let f = fold(metin);
    f.split(|c: char| !c.is_alphanumeric()).any(|w| KOK.iter().any(|k| w.starts_with(k)) || w.strip_suffix("mm").is_some_and(|n| n.parse::<u32>().is_ok()))
}

/// "Notlara süt yerine ayran yaz": "yerine" yazilacak sozun parcasidir. "Ahmet yerine Mehmet'e yaz" ise duzeltmedir.
fn yazdirir(v: &[&str]) -> bool {
    v.len() > 4 && matches!(v.last(), Some(&("yaz" | "gonder" | "yolla" | "de" | "soyle")))
}

/// Soz suren isi mi duzeltiyor? Kendi basina anlamli yeni komut ve durdurma duzeltme degildir.
fn duzeltme_mi(metin: &str) -> bool {
    if metin.trim_start().starts_with('/') || model::onek(metin).is_some() || crate::ogrenilen::is_degil(metin) {
        return false;
    }
    let f = fold(metin);
    let mut v: Vec<&str> = f.split_whitespace().map(|k| k.trim_matches(|c: char| !c.is_alphanumeric())).filter(|k| !k.is_empty()).collect();
    let soru = f.contains('?') || v.iter().any(|k| matches!(*k, "mi" | "mu" | "misin" | "musun" | "ne" | "nasil" | "neden" | "niye" | "kim" | "kac" | "nerede" | "hangi"));
    let dolgu = |k: &str| matches!(k, "ajan" | "hey" | "tamam" | "peki" | "lutfen" | "simdi" | "ya");
    let isaret = |k: &str| matches!(k, "hayir" | "yok" | "yanlis" | "olmadi" | "pardon" | "aslinda" | "dur" | "duzelt" | "duzeltiyorum");
    // "Yanlış yazımları düzelt" yeni bir istektir: bu sozcukler yalniz ardindan duraklanirsa isaret sayilir.
    let durakli = |k: &str| {
        !matches!(k, "yanlis" | "yok" | "duzelt")
            || f.split_whitespace().find(|h| h.trim_matches(|c: char| !c.is_alphanumeric()) == k).is_some_and(|h| h.ends_with([',', '.', '!', ':', ';', '…']))
    };
    let mut isaretli = false;
    while let Some(k) = v.first().copied().filter(|k| dolgu(k) || isaret(k) && durakli(k)) {
        isaretli |= isaret(k);
        v.remove(0);
    }
    let kalan = v.join(" ");
    // Isi birakma ve yeni is sozleri her zamanki yoldan gider.
    if v.is_empty()
        || devam::vazgec_mi(&kalan)
        || matches!(v[0], "vazgec" | "vazgectim" | "bosver" | "birak" | "iptal" | "durdur" | "kes" | "yeter")
        || matches!(kalan.as_str(), "bunu birak" | "onu birak" | "isi birak")
        || ["yeni is", "yeni gorev", "yeni bir", "baska bir is", "bos ver"].iter().any(|b| kalan.starts_with(b))
    {
        return false;
    }
    if isaretli
        || v.iter().any(|k| matches!(*k, "degil" | "yerine")) && !soru && !komut_gibi(metin) && !yazdirir(&v)
        || ["bir de ", "ayrica ", "sonra da ", "ardindan "].iter().any(|b| kalan.starts_with(b))
    {
        return true;
    }
    if soru || !isi_keser(metin) || crate::soru::kesin_mi(metin) || crate::dogal::komut(metin).is_some() {
        return false;
    }
    if matches!(v[0], "onu" | "ona" | "onun" | "bunu" | "buna" | "sunu" | "suna" | "oraya" | "buraya" | "orayi" | "burayi" | "digerini" | "obur" | "oburunu" | "soldaki" | "sagdaki" | "ustteki" | "alttaki" | "daha") {
        return true;
    }
    // Tek basina ne istedigi anlasilmayan kisa parca: "Mehmet'e", "mavi olsun".
    v.len() <= 4 && !komut_gibi(metin) && !bagimsiz_komut_mu(metin) && matches!(karar_ver(metin), Karar::Sor(s) if s.ends_with('?'))
}

fn kilit<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|x| x.into_inner())
}

/// Kullaniciya gosterilecek metin ve bunun bir soru olup olmadigi.
/// Modelin sectigi ozellik baslayabilir mi? Err: kullaniciya soylenecek neden.
fn ozellik_onayi(ui: &Ui, stop: &StopToken, komut: &str, istek: &str, aracli: bool) -> std::result::Result<(), &'static str> {
    use crate::dogal::Izin;
    match crate::dogal::izin(komut, istek) {
        Izin::Yok => Err("Bunu hangi özellikle yapacağımı anlayamadım; başka türlü söyler misin?"),
        Izin::Dogrudan if !aracli => Ok(()),
        // Ekrani ya da bir dosyayi gordukten sonra secilen komut oradaki yazidan gelmis olabilir.
        _ => {
            let r = ConfirmRequest { title: "Bunu mu istedin?".into(), detail: komut.into(), needs_click: false, siradan: !aracli && olagan_ozellik(komut) };
            if izin_iste(ui, &r, stop, Duration::from_secs(60)) { Ok(()) } else { Err("Tamam, başlatmadım.") }
        }
    }
}

/// Uygulama acan, cizen ya da pencere kapatan ozellik.
fn olagan_ozellik(komut: &str) -> bool {
    matches!(komut.split_whitespace().next(), Some("/ac" | "/ciz" | "/tarayici"))
}

fn cevap(e: &Engine, s: Son) -> (String, bool) {
    match s {
        Son::Tamam(m) if e.mode() == Mode::DryRun => (format!("Deneme modu, hiçbir şeye dokunulmadı. {m}"), false),
        Son::Tamam(m) | Son::Olmadi(m) => (m, false),
        Son::Soru(m) => (m, true),
        Son::Komut { komut, .. } => (format!("Ajan özelliği: {komut}"), false),
        Son::Durduruldu => (DURDU.into(), false),
        // Tek komutluk surecte "devam et" yoktur; cubuk bunu kendisi karsilar.
        Son::Kesildi(_) => ("Fareyi ya da klavyeyi kullandığın için işi bıraktım; hazır olunca yeniden iste.".into(), false),
    }
}

/// Cubuk acmadan tek istek; karar cubuktakiyle aynidir.
pub fn tek_gorev(c: &Cekirdek, metin: &str) -> String {
    let (saglayici, istek) = model::onek(metin).map_or((None, metin), |(s, m)| (Some(s), m));
    match karar_ver(istek) {
        Karar::Sor(s) => s.into(),
        Karar::Model { seviye, ekran, neden } => {
            println!("karar: {seviye:?}, {ekran:?} ({neden})");
            let bilgi = onden_ac(&c.engine, &c.stop, istek, &|m| println!("{m}"));
            let g = Gorev { istek: istek.into(), gecmis: String::new(), saglayici, seviye, ekran, akan: false, sesli: false, bilgi, yapilan: None, teyit: false, agiz: None };
            cevap(&c.engine, model::yurut(&c.engine, &c.stop, &g, &|m| println!("{m}"))).0
        }
    }
}

/// Kisa yanit veya nesne parcasi yerine kendi basina anlamli bir komut mu?
fn bagimsiz_komut_mu(metin: &str) -> bool {
    if crate::aninda::sinifla(metin).is_some() || crate::dogal::komut(metin).is_some() {
        return true;
    }
    let temiz = fold(metin);
    let temiz = temiz.trim_end_matches(|c: char| !c.is_alphanumeric()).trim();
    let kelimeler: Vec<&str> = temiz
        .split_whitespace()
        .map(|k| k.trim_matches(|c: char| !c.is_alphanumeric()))
        .filter(|k| !k.is_empty())
        .collect();
    if kelimeler.len() < 2 {
        return false;
    }
    const FIILLER: &[&str] = &[
        "ac", "acsana", "acar", "acilir", "aciliyor",
        "kapat", "kapa", "gir", "yaz", "gonder", "sil",
        "baslat", "bul", "ara", "goster", "oynat", "durdur",
        "ozetle", "cevir", "cal", "olustur", "indir", "kaydet",
    ];
    kelimeler.iter().any(|k| FIILLER.contains(k))
}

/// Bir istek icin en cok bir kez sorulur; cevaptan sonra hala belirsizse guclu model ilgilenir.
fn tamamla(yarim: Option<String>, metin: &str) -> (String, Karar) {
    let Some(once) = yarim else { return (metin.into(), karar_ver(metin)) };
    if bagimsiz_komut_mu(metin) {
        return (metin.into(), karar_ver(metin));
    }
    let istek = format!("{once}: {metin}");
    let karar = sorusuz(karar_ver(&istek));
    (istek, karar)
}

/// Soru sorulamayacaksa belirsiz istekle guclu model ilgilenir.
fn sorusuz(k: Karar) -> Karar {
    match k {
        Karar::Sor(_) => Karar::Model { seviye: Seviye::Zor, ekran: karar::Ekran::Liste, neden: "soru sorulamaz" },
        k => k,
    }
}

/// Kararin isabetini olcmek icin; istegin metni yazilmaz. Yazilamazsa is aksamaz.
fn karar_yaz(yol: &Path, istek: &str, k: &Karar, model: Option<&str>) {
    if std::fs::metadata(yol).is_ok_and(|m| m.len() > 1_000_000) {
        return;
    }
    let _ = yol.parent().map(std::fs::create_dir_all);
    let zaman = std::time::SystemTime::UNIX_EPOCH.elapsed().map_or(0, |d| d.as_secs());
    let (sonuc, neden) = match k {
        Karar::Sor(_) => ("sor".to_string(), "belirsiz"),
        Karar::Model { seviye, ekran, neden } => (format!("{seviye:?}/{ekran:?}"), *neden),
    };
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(yol) {
        let n = istek.split_whitespace().count();
        let model = serde_json::json!(model);
        let _ = writeln!(f, r#"{{"zaman":{zaman},"sozcuk":{n},"karar":"{sonuc}","neden":"{neden}","model":{model}}}"#);
    }
}

/// Modelsiz ya da onden acilan isi sayar; istek, ad ve metin yazilmaz.
fn yol_yaz(ne: &str) {
    let Some(yol) = veri_klasoru().map(|k| k.join("kararlar.jsonl")) else { return };
    if std::fs::metadata(&yol).is_ok_and(|m| m.len() > 1_000_000) {
        return;
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(yol) {
        let _ = writeln!(f, r#"{{"yol":"{ne}"}}"#);
    }
}

/// Gorevin nasil bittigi ve suresi; model cevabinin metni yazilmaz.
fn sonuc_yaz(yol: &Path, s: &Son, sure: Duration) {
    if std::fs::metadata(yol).is_ok_and(|m| m.len() > 1_000_000) {
        return;
    }
    let tur = match s {
        Son::Tamam(_) => "tamam",
        Son::Soru(_) => "soru",
        Son::Komut { .. } => "komut",
        Son::Durduruldu => "durduruldu",
        Son::Kesildi(_) => "kesildi",
        Son::Olmadi(_) => "olmadi",
    };
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(yol) {
        let _ = writeln!(f, r#"{{"sonuc":"{tur}","sn":{:.1}}}"#, sure.as_secs_f32());
    }
}

fn akislar() -> Result<Workflows> {
    let k = veri_klasoru().ok_or_else(|| Error::Os("LOCALAPPDATA yok".into()))?;
    Workflows::load(&k.join("akislar.json")).map_err(os)
}
fn os(e: std::io::Error) -> Error {
    Error::Os(e.to_string())
}

/// Yapilan adimin ekrandaki kisa etiketi. Banka penceresinde ve gizli alanda oge adi yazilmaz.
fn adim_etiketi(c: &motor::Cue) -> String {
    const EN_UZUN: usize = 32;
    let gizli = |ad: &str| {
        let ad = guvenlik::fold(ad);
        let kelime = |k: &str| ad.split(|c: char| !c.is_alphanumeric()).any(|p| p == k);
        ["parola", "sifre", "password", "passcode", "iban", "kart", "card", "guvenlik kodu", "dogrulama kodu", "hesap no"]
            .iter()
            .any(|k| ad.contains(k))
            || ["pin", "cvv", "cvv2", "cvc", "otp", "tckn"].iter().any(|k| kelime(k))
    };
    let banka = |w: &WindowInfo| guvenlik::is_banking_or_checkout(w) || guvenlik::is_blocked_window(w);
    let ad = c.name.map(str::trim).filter(|a| !a.is_empty() && !gizli(a) && !c.window.is_some_and(banka));
    let Some(ad) = ad else { return c.verb.into() };
    let kisa: String = ad.chars().take(EN_UZUN).collect();
    let devam = if ad.chars().count() > EN_UZUN { "…" } else { "" };
    format!("{}: {}{devam}", c.verb, kisa.trim_end())
}

#[cfg(test)]
#[test]
fn adim_etiketi_gizli_adi_yazmaz() {
    let pencere = |baslik: &str| WindowInfo {
        hwnd: 1,
        pid: 1,
        start_time: 1,
        exe: "chrome.exe".into(),
        title: baslik.into(),
        rect: ortak::Rect::default(),
        foreground: true,
        elevated: false,
    };
    let e = |ad: Option<&str>, baslik: &str| {
        let w = pencere(baslik);
        adim_etiketi(&motor::Cue { rect: None, verb: "Tıklıyor", name: ad, window: Some(&w), click: true, hold: true })
    };
    assert_eq!(e(Some("Ara"), "Haberler"), "Tıklıyor: Ara");
    assert_eq!(e(Some("Pinterest'te paylaş"), "Haberler"), "Tıklıyor: Pinterest'te paylaş");
    for ad in [None, Some(" "), Some("Şifre"), Some("PAROLANIZ"), Some("PIN"), Some("Kart Numarası"), Some("IBAN")] {
        assert_eq!(e(ad, "Haberler"), "Tıklıyor", "{ad:?}");
    }
    assert_eq!(e(Some("Devam"), "Akbank İnternet Bankacılığı"), "Tıklıyor");
    let uzun = e(Some(&"ş".repeat(90)), "Haberler");
    assert!(uzun.ends_with('…') && uzun.chars().count() == "Tıklıyor: ".chars().count() + 33);
}

fn sekil_cevir(s: motor::OverlayShape) -> arayuz::Shape {
    let ton = |t: motor::OverlayTone| match t {
        motor::OverlayTone::Accent => arayuz::Tone::Accent,
        motor::OverlayTone::Ok => arayuz::Tone::Ok,
        motor::OverlayTone::Warn => arayuz::Tone::Warn,
        motor::OverlayTone::Stop => arayuz::Tone::Stop,
    };
    match s {
        motor::OverlayShape::Box { rect, tone } => arayuz::Shape::Box { rect, tone: ton(tone) },
        motor::OverlayShape::Circle { x, y, r, tone } => arayuz::Shape::Circle { x, y, r, tone: ton(tone) },
        motor::OverlayShape::Arrow { from, to, tone } => arayuz::Shape::Arrow { from, to, tone: ton(tone) },
        motor::OverlayShape::Label { x, y, text, tone } => arayuz::Shape::Label { x, y, text, tone: ton(tone) },
    }
}

/// Once tam ad; yoksa adin icinde gecenler. Birden cok sonuc tahmin edilmez.
fn adla_bul(ogeler: &[Element], ad: &str) -> Vec<u32> {
    let aranan = fold(ad);
    if aranan.is_empty() {
        return Vec::new();
    }
    let sec = |f: &dyn Fn(&str) -> bool| -> Vec<u32> {
        ogeler.iter().filter(|e| e.enabled && f(&fold(&e.name))).map(|e| e.no).collect()
    };
    let tam = sec(&|n| n == aranan);
    if tam.is_empty() { sec(&|n| n.contains(&aranan)) } else { tam }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    #[ignore = "Windows komut cubugu yonlendirme olcumu, uygulama acmaz"]
    fn komut_gecikmesi() {
        let c = kur(Secenek { mode: Mode::DryRun, only_app: None }).unwrap();
        let mut cubuk = Cubuk::new(c.ui.clone(), c.stop.clone(), c.mesgul.clone(), c.havuz.clone(), c.isler.clone());
        for sesli in [false, true] {
            for metin in ["Chrome'u aç", "Spotify'ı aç", "Not defterini aç", "YouTube'u aç"] {
                let mut sureler = Vec::new();
                for _ in 0..31 {
                    let t = Instant::now();
                    let sonuc = cubuk.yap_secenekle(&c.engine, metin, sesli);
                    sureler.push(t.elapsed().as_micros());
                    assert!(sonuc.starts_with("Deneme modu"), "{metin}: {sonuc}");
                }
                sureler.sort_unstable();
                println!("sesli={sesli} {metin}: medyan={} us p95={} us", sureler[15], sureler[29]);
            }
        }
    }

    #[test]
    fn sohbet_kapat_acmaz_ac_kapatmaz() {
        assert_eq!((sohbet_istegi("ac", false), sohbet_istegi("kapat", true)), (Ok(true), Ok(false)));
        assert!(sohbet_istegi("aç", true).is_err() && sohbet_istegi("KAPAT", false).is_err() && sohbet_istegi("x", true).is_err());
        assert_eq!((sohbet_istegi("", false), sohbet_istegi("", true)), (Ok(true), Ok(false)));
    }

    #[test]
    fn duzenle_sor_yazim_farkina_takilmaz() {
        let k = |s: &str| {
            let (kok, arg) = s.split_once(' ').unwrap();
            sorulan_klasor(&fold(kok), arg)
        };
        assert_eq!(k("/düzenle SOR İndirilenler").as_deref(), Some("İndirilenler"));
        assert_eq!(k(r"/duzenle sor C:\Ders Notları\Fizik").as_deref(), Some(r"C:\Ders Notları\Fizik"));
        assert!(k(r"/duzenle C:\sor x").is_none() && k("/duzenle sor").is_none() && k("/kasa sor x").is_none());
    }

    #[test]
    fn yeni_ise_gecis_durdurmadan_ayrilir() {
        let genel = StopToken::new();
        let gorev = genel.alt();
        assert!(!yerini_aldi(&gorev, &genel));
        gorev.stop();
        assert!(yerini_aldi(&gorev, &genel));
        genel.stop();
        assert!(!yerini_aldi(&gorev, &genel));
    }

    fn suren(adimlar: &str) -> Suren {
        Suren { istek: "Ahmet'e rapor yolla".into(), saglayici: None, seviye: Seviye::Kolay, ekran: karar::Ekran::Yok, adimlar: adimlar.into(), teyit: true }
    }

    #[test]
    fn canli_duzeltme_bagimsiz_komuttan_ayrilir() {
        for m in [
            "hayır, Mehmet'e gönder", "Yanlış, soldaki düğme", "dur, önce kaydet", "aslında mavi olsun", "Ahmet değil Mehmet",
            "Ahmet yerine Mehmet'e yaz", "bir de tarihi ekle", "onu sağa taşı",
        ] {
            assert!(duzeltme_mi(m), "{m}");
        }
        for m in [
            "Chrome'u aç", "şimdi Chrome'u aç", "sesi kıs", "/canli kapat", "claude: hava nasıl", "dur", "hayır", "hayır, vazgeç", "boşver",
            "Yanlış yazımları düzelt", "Ahmet'e bugün değil yarın geliyorum yaz", "Notlara süt yerine ayran yaz",
            "hayır boşver, Chrome'u aç", "yeni görev: Spotify'ı aç", "WhatsApp'ta Ahmet'e geliyorum yaz", "",
        ] {
            assert!(!duzeltme_mi(m), "{m}");
        }
    }

    #[test]
    fn cizim_duzeltmesi_baska_istekten_ayrilir() {
        for m in ["kalınlığı 10 mm yap", "delikleri de 8 mm yap", "köşeleri yuvarla", "boyunu 80mm yap"] {
            assert!(cizim_duzeltmesi(m), "{m}");
        }
        for m in ["Chrome'u aç", "sesi kıs", "Ahmet'e yaz"] {
            assert!(!cizim_duzeltmesi(m), "{m}");
        }
    }

    #[test]
    fn canli_duzeltme_istegi_adimlari_ve_teyidi_korur() {
        let y = suren("- “Rapor” tıklanıyor → yapıldı\n").duzeltilmis(" hayır, Mehmet'e ", false, true);
        assert!(y.istek.starts_with("Ahmet'e rapor yolla\n") && y.istek.ends_with(": hayır, Mehmet'e") && y.sesli);
        let Kalan::Model { ekran, adimlar, teyit, .. } = y.kalan else { panic!() };
        assert_eq!((ekran, adimlar.as_str(), teyit), (karar::Ekran::Liste, "- “Rapor” tıklanıyor → yapıldı\n", true));
    }

    #[test]
    fn canli_iz_yalniz_dokunan_adimlari_tutar() {
        assert!(canli_adim("“Gönder” tıklanıyor…").is_some_and(|a| a.contains("“Gönder” tıklanıyor → ") && a.ends_with('\n')));
        assert!(canli_adim("Komut çalıştırıyor…").is_some());
        for m in ["Ekrana bakıyor…", "Claude (hızlı) çalışıyor…", "fatura.pdf okunuyor…", "Hızlı model takıldı, iş güçlü modele geçiyor."] {
            assert!(canli_adim(m).is_none(), "{m}");
        }
    }

    #[test]
    fn kesilen_isin_kaydi_kalir_bitenin_silinir() {
        for kes in [true, false] {
            let (mesgul, yer, stop) = (Arc::new(AtomicBool::new(true)), SurenYeri::default(), StopToken::new().alt());
            *kilit(&yer) = Some(suren(""));
            let b = Birak(mesgul.clone(), yer.clone(), stop.clone());
            if kes {
                stop.stop();
            }
            drop(b);
            assert_eq!((kilit(&yer).is_some(), mesgul.load(Ordering::SeqCst)), (kes, false));
        }
    }

    #[test]
    fn ogretmen_ekransiz_gitmez() {
        use karar::Ekran::*;
        assert_eq!((ogretmen_ekrani(Yok, true), ogretmen_ekrani(Yok, false), ogretmen_ekrani(Goruntu, true)), (Liste, Yok, Goruntu));
    }

    #[test]
    fn sinav_cevabi_komuttan_ayrilir() {
        for m in ["müziği durdur", "chrome'u aç", "claude: hava nasıl", "sesli not al", "WhatsApp'ta Ahmet'e geliyorum yaz"] {
            assert!(komut_gibi(m), "{m}");
        }
        for m in ["90", "a", "c şıkkı", "kinetik enerji korunur", "2,5 m/s", "kütle merkezi sabit kalır"] {
            assert!(!komut_gibi(m), "{m}");
        }
    }

    #[test]
    fn soylenen_istek_isi_keser_ses_tuslari_kesmez() {
        for m in ["chrome'u aç", "şimdi Chrome'u aç", "ekran görüntüsü al", "Ahmet'e yarın geliyorum yaz"] {
            assert!(isi_keser(m), "{m}");
        }
        for m in ["sesi kıs", "Müziği durdur.", "sonraki şarkı"] {
            assert!(!isi_keser(m), "{m}");
        }
    }

    fn oge(no: u32, name: &str) -> Element {
        Element {
            no, role: "button".into(), name: name.into(), value: None,
            rect: Rect { x: 0, y: 0, w: 9, h: 9 }, enabled: true, focused: false, password: false,
            hwnd: 1, runtime_id: vec![no as i32], acts: vec![],
        }
    }

    #[test]
    fn bir_kez_sorulur_sonra_modele_gider() {
        assert!(matches!(sorusuz(karar_ver("bunu sil")), Karar::Model { seviye: Seviye::Zor, .. }));
        let (i, k) = tamamla(None, "bunu sil");
        assert!(matches!(k, Karar::Sor(_)));
        let (i, k) = tamamla(Some(i), "eski rapor dosyasını");
        assert_eq!(i, "bunu sil: eski rapor dosyasını");
        assert!(matches!(k, Karar::Model { seviye: Seviye::Zor, .. }));
        assert!(matches!(tamamla(Some("şunu yap".into()), "şey").1, Karar::Model { seviye: Seviye::Zor, .. }));
    }

    #[test]
    fn bagimsiz_komut_eski_yarim_cumleye_yapismaz() {
        let (i1, _) = tamamla(Some("Solüksiyon saçılıyor.".into()), "SolidWorks açılır mı?");
        assert!(!i1.contains("Solüksiyon"), "{i1}");
        let (i2, _) = tamamla(Some("Peki, uzdogan yaz, 0-1 yaz.".into()), "WhatsApp aç");
        assert!(!i2.contains("uzdogan"), "{i2}");
        let (i3, _) = tamamla(Some("bunu sil".into()), "eski rapor dosyasını");
        assert_eq!(i3, "bunu sil: eski rapor dosyasını");
        // "Evet" ikinci sorunun da cevabidir; tek basina yeni istek sayilip "bununla ne yapayım" sorulmaz.
        let (i4, k4) = tamamla(Some("temayı değiştir: koyuyu".into()), "Evet.");
        assert_eq!(i4, "temayı değiştir: koyuyu: Evet.");
        assert!(matches!(k4, Karar::Model { .. }));
        assert!(!bagimsiz_komut_mu("evet"));
        assert!(!bagimsiz_komut_mu("hayır"));
        assert!(!bagimsiz_komut_mu("Ahmet'e"));
        assert!(!bagimsiz_komut_mu("şey"));
    }

    #[test]
    fn kisi_sorusunun_cevabi() {
        use crate::mesaj::{Hedef, Is};
        let sor = |adaylar: &[&str], c: &str| {
            let is = Is { hedef: Hedef::WhatsApp("bedim".into()), metin: "selam".into(), gonder: true };
            let s = MesajSorusu { is, adaylar: adaylar.iter().map(|a| a.to_string()).collect(), zaman: Instant::now() };
            mesaj_cevabi(s, c).map(|o| o.map(|i| i.hedef))
        };
        let kisi = |a: &str| Some(Some(Hedef::WhatsApp(a.into())));
        assert_eq!(sor(&["Kankam"], "Evet."), kisi("Kankam"));
        assert_eq!(sor(&["Kankam"], "evet kankam"), kisi("Kankam"));
        assert_eq!(sor(&["Ahmet A", "Ahmet B"], "Ahmet B'ye"), kisi("Ahmet B"));
        assert_eq!(sor(&["Kankam"], "hayır"), Some(None));
        assert_eq!(sor(&["Ahmet A", "Ahmet B"], "evet"), None);
        assert_eq!(sor(&["Kankam"], "chrome'u aç"), None);
    }

    #[test]
    fn karar_kaydinda_istek_metni_yok() {
        let yol = std::env::temp_dir().join(format!("ajan-karar-{}.jsonl", std::process::id()));
        karar_yaz(&yol, "gizli cümle", &karar_ver("gizli cümle"), Some("model-x"));
        let s = std::fs::read_to_string(&yol).unwrap();
        let _ = std::fs::remove_file(&yol);
        assert!(s.contains("\"sozcuk\":2") && s.contains("\"model\":\"model-x\"") && !s.contains("gizli"), "{s}");
    }

    #[test]
    fn ad_once_tam_sonra_parca_eslesir() {
        let l = [oge(1, "Kaydet"), oge(2, "Farklı Kaydet"), oge(3, "İptal"), oge(4, "Farklı Aç")];
        assert_eq!(adla_bul(&l, "kaydet"), [1]);
        assert_eq!(adla_bul(&l, "İPTAL"), [3]);
        assert_eq!(adla_bul(&l, "farklı"), [2, 4]);
        assert!(adla_bul(&l, "yok").is_empty() && adla_bul(&l, " ").is_empty());
    }

    #[test]
    fn izin_yalniz_siradan_isi_gecirir() {
        let stop = StopToken::new();
        let r = |siradan| ConfirmRequest { title: "Onay gerekiyor".into(), detail: "x".into(), needs_click: true, siradan };
        assert_eq!(izin_karari(&r(true), true, &stop), Some(true));
        assert_eq!(izin_karari(&r(true), false, &stop), None);
        assert_eq!(izin_karari(&r(false), true, &stop), None);
        assert_eq!(izin_karari(&r(false), false, &stop), None);
        stop.pause();
        assert_eq!(izin_karari(&r(true), true, &stop), Some(false));
        stop.stop();
        for siradan in [true, false] {
            for onaysiz in [true, false] {
                assert_eq!(izin_karari(&r(siradan), onaysiz, &stop), Some(false));
            }
        }
    }

    #[test]
    fn olagan_ozellik_ayrimi() {
        for k in ["/ac spotify", "/ciz 10 mm küp", "/tarayici kapat"] {
            assert!(olagan_ozellik(k), "{k}");
        }
        for k in ["/zamanla 9 rapor", "/calis sil", "/hatirlat sil 1", "/bekle uyut", "/sayfa http://a.com", "/rutin", "/ackapa", ""] {
            assert!(!olagan_ozellik(k), "{k}");
        }
    }

    #[test]
    fn izin_metni_yine_sorulacaklari_soyler() {
        for s in ["Banka", "satın alma", "silme", "kurulum", "terminal", "Parola", "yönetici"] {
            assert!(ILK_IZIN_METNI.contains(s), "{s}");
        }
    }
}
