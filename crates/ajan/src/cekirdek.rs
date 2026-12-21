//! Parcalarin birlestigi yer: motor, nobetci, arayuz ve cubuktan gelen komutlar.
use crate::acilir::acilir_mi;
use crate::ayarlar::Ayarlar;
use crate::model::{self, Gorev, Saglayici, Son};
use crate::sesli::Ses;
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
    _pano_izleyici: crate::panolar::PanoIzleyici,
    _dosya_izleyici: crate::hafiza::DosyaIzleyici,
    _guard: Arc<Guard>,
}
impl Cekirdek {
    /// Hem hizli (Sonnet) hem guclu (Opus) Claude oturumlarini ve Whisper modelini onceden isitir.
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
        let _ = baslat("isit-ollama", move || {
            let ayar = Ayarlar::yukle();
            if ayar.hibrit_yerel || ayar.saglayici.eq_ignore_ascii_case("ollama") || ayar.saglayici.eq_ignore_ascii_case("hibrit") {
                crate::api::ollama_isit(&ayar);
            }
        });
        let _ = baslat("temizlik", crate::temizlik::baslangic_temizligi);
    }

    /// API'siz eller serbest surekli dinleme (sohbet) modunu baslatir.
    pub fn sohbet_baslat(&self) {
        self.ses.sohbet_baslat(&self.ui, &self.stop, &self.mesgul, &self.isler);
    }
}
impl Drop for Cekirdek {
    fn drop(&mut self) {
        self.ses.sohbet_kapat(&self.ui);
        self.havuz.kapat();
        self.engine.release();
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
        UiConfig { mode: s.mode, autostart_args: "cubuk".into(), ..UiConfig::default() },
    )?;

    if let Some(ref k) = ayar.kisayol {
        ui.set_hotkey(Some(k));
        std::thread::sleep(Duration::from_millis(50));
    } else if ui.hotkey_error().is_some() {
        // AltGr birlesimleri (Ctrl+Alt+harf) Turkce klavyede harf yazar; o yuzden secilmez.
        ui.set_hotkey(Some("ctrl+shift+space"));
        std::thread::sleep(Duration::from_millis(50));
    }

    let nobet = guard.clone();
    let gosterge = ui.clone();
    let cizim_ui = ui.clone();
    let engine = Arc::new(
        Engine::new(
            Parts {
                screen: Arc::new(GdiScreen),
                input: Arc::new(SendInputDevice::new(yazma_ayari())),
                elements: Arc::new(UiaElements::new()),
                desktop: Arc::new(WinDesktop::new()),
                confirm: Arc::new(Onay(ui.clone())),
                risk: Arc::new(|a: &Action, c: &RiskContext| guvenlik::assess(a, c)),
                stop: stop.clone(),
                active: Arc::new(move |acik| nobet.set_active(acik)),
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
        // Beklemeden cizer; eylemi geciktirmez.
        .with_pointer(Arc::new(move |r, ad| {
            gosterge.show_target(r, &ad.chars().take(60).collect::<String>());
        }))
        .with_overlay(Arc::new(move |sekiller| match sekiller {
            Some(s) => cizim_ui.draw(s.into_iter().map(sekil_cevir).collect()),
            None => cizim_ui.clear(),
        })),
    );
    let _ = motor_yeri.set((Arc::downgrade(&engine), ui.clone()));

    let (e, u, st, sd, hv) = (Arc::downgrade(&engine), ui.clone(), stop.clone(), ses.clone(), havuz.clone());
    baslat("durum", move || durum_izle(&e, &u, &st, &sd, &hv))?;
    let (e, u, st, hv, ms) =
        (Arc::downgrade(&engine), ui.clone(), stop.clone(), havuz.clone(), mesgul.clone());
    baslat("cubuk", move || {
        let mut c = Cubuk::new(u, st, ms, hv);
        for (metin, _sesli) in is_rx {
            let Some(e) = e.upgrade() else { return };
            let cevap = c.yap(&e, &metin);
            // Is modele gittiyse sonucu gorev bildirir; cubuk simdi acilirsa tiklamalarin onune gecer.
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
    let _pano_izleyici = crate::panolar::PanoIzleyici::baslat();
    let _dosya_izleyici = crate::hafiza::DosyaIzleyici::baslat(ayar.clone());
    Ok(Cekirdek { engine, ui, cikis, stop, ses, mesgul, isler: is_tx, havuz, _hatirlatici, _pano_izleyici, _dosya_izleyici, _guard: guard })
}

/// Yaniti stderr'e yazar; icerik yazilmaz.
struct Onay(Ui);
impl Confirm for Onay {
    fn ask(&self, r: &ConfirmRequest, s: &StopToken, t: Duration) -> bool {
        let evet = self.0.ask(r, s, t);
        eprintln!("onay yaniti: {}", if evet { "izin" } else { "ret" });
        evet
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
            if crate::sesli::dur_komutu_mu(&t) {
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
        UiEvent::MicToggle => ses.dinle_ya_da_birak(ui, stop, isler),
        UiEvent::MicHoldStart => ses.basili_baslat(ui, stop, isler),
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

fn durum_izle(engine: &Weak<Engine>, ui: &Ui, stop: &StopToken, ses: &Ses, havuz: &model::Havuz) {
    let mut son = Status::Ready;
    let mut son_vram_denetim = Instant::now();
    while let Some(e) = engine.upgrade() {
        let simdi = match stop.state() {
            GuardState::Stopped => Status::Stopped,
            _ if ses.dinliyor() => Status::Listening,
            GuardState::Paused => Status::Paused,
            GuardState::Ready if e.status().busy => Status::Working,
            GuardState::Ready => Status::Ready,
        };
        drop(e);
        if simdi != son {
            if simdi == Status::Stopped {
                ses.sohbet_kapat(ui);
                ses.sus();
                havuz.kapat();
            }
            if simdi == Status::Paused {
                eprintln!("duraklatildi: {}", giris::pause_cause());
            }
            ui.set_status(simdi);
            son = simdi;
        }
        if son_vram_denetim.elapsed() >= Duration::from_secs(60) {
            ses.vram_uyut_gerekirse();
            son_vram_denetim = Instant::now();
        }
        let uyku_ms = if son == Status::Ready { 250 } else { 100 };
        std::thread::sleep(Duration::from_millis(uyku_ms));
    }
}

struct Cubuk {
    ui: Ui,
    stop: StopToken,
    desktop: WinDesktop,
    parser: Parser,
    basla: Instant,
    /// Ekranda numaralari duran bakis.
    numarali: Option<u64>,
    /// Son akis kaydindan beri yapilanlar; None: tekrarlanamayan bir adim var.
    kayit: Option<Vec<Action>>,
    /// Sorulan soruyu bekleyen istek; sonraki cumle (en gec 25 sn icinde) onu tamamlar.
    yarim: Arc<Mutex<Option<(String, Instant)>>>,
    /// Modelde suren gorev var.
    mesgul: Arc<AtomicBool>,
    havuz: Arc<model::Havuz>,
    /// Son `/ara` sonuclarinin dosya yollari (`/ac 1` ile acmak icin).
    son_arama: Arc<Mutex<Vec<String>>>,
    /// Cok turlu sohbet hafizasi (son 8 tur).
    sohbet: Arc<Mutex<crate::sohbet::Sohbet>>,
    /// Adim adim etkilesimli rehber oturumu.
    rehber: crate::rehber::RehberYonetici,
}

impl Cubuk {
    fn new(ui: Ui, stop: StopToken, mesgul: Arc<AtomicBool>, havuz: Arc<model::Havuz>) -> Self {
        Cubuk {
            ui,
            stop,
            desktop: WinDesktop::new(),
            parser: Parser::new(),
            basla: Instant::now(),
            numarali: None,
            kayit: Some(Vec::new()),
            yarim: Arc::default(),
            mesgul,
            havuz,
            son_arama: Arc::default(),
            sohbet: Arc::new(Mutex::new(crate::sohbet::Sohbet::new())),
            rehber: crate::rehber::RehberYonetici::new(),
        }
    }

    fn yap(&mut self, e: &Arc<Engine>, metin: &str) -> String {
        let trim = metin.trim();
        let low = trim.to_lowercase();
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
        if let Some(sorgu) = trim.strip_prefix("/ara ").or_else(|| trim.strip_prefix("/bul ")) {
            self.ui.say("Aranıyor…");
            let sorgu = sorgu.to_string();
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
        if let Some(no_s) = trim.strip_prefix("/ac ").or_else(|| trim.strip_prefix("/aç ")) {
            let Ok(no) = no_s.trim().parse::<usize>() else {
                return "Örnek kullanım: `/ac 1`".into();
            };
            let yol = kilit(&self.son_arama).get(no.saturating_sub(1)).cloned();
            let Some(yol) = yol else {
                return format!("{no} numaralı arama sonucu yok; önce `/ara <konu>` yaz.");
            };
            return match std::process::Command::new("explorer.exe").arg(&yol).spawn() {
                Ok(_) => format!("Açıldı: `{yol}`"),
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
        if low == "/panolar" || low.starts_with("/panolar ") {
            return crate::panolar::komut_isle(trim);
        }
        if low == "/baslangic" || low == "/başlangıç" || low.starts_with("/baslangic ") || low.starts_with("/başlangıç ") {
            return crate::baslangic::komut_isle(trim);
        }
        if let Some(arg) = trim.strip_prefix("/dosya ") {
            let (yol, soru) = crate::dosya_birak::argumanlari_ayir(arg);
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
            self.ui.say(if arg.trim().is_empty() { "GPU VRAM okunuyor…" } else { "VRAM boşaltılıyor…" });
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
            self.ui.say("Sesli not dinleniyor… (konuş, bitince 2 sn sus)");
            let (ui, st) = (self.ui.clone(), self.stop.clone());
            let _ = baslat("sesnot", move || {
                let a = Ayarlar::yukle();
                let msj = crate::sesnot::kaydet_sesli_not(
                    &a.ollama_url,
                    &a.ollama_model,
                    &|| st.state() == GuardState::Stopped,
                    &|s| ui.say(s),
                )
                .unwrap_or_else(|e| e);
                ui.notify(&msj);
            });
            return String::new();
        }
        if matches!(low.as_str(), "/cevir" | "/çevir" | "/ozetle" | "/özetle" | "/acikla" | "/açıkla") {
            let islem = low.trim_start_matches('/').to_string();
            let _ = self.one_birak();
            match crate::secili::secili_metni_al(e) {
                Ok(secili) => {
                    let istem = crate::secili::istem_hazirla(&islem, &secili);
                    return self.modele(e, &istem, None);
                }
                Err(err) => return err,
            }
        }
        if let Some((s, istek)) = model::onek(metin) {
            return self.modele(e, istek, Some(s));
        }
        if let Some(yanit) = crate::aninda::dene_calistir(metin) {
            return yanit;
        }
        let p = self.parser.parse(metin, self.basla.elapsed().as_millis() as u64);
        if p == Parsed::NotInstant {
            return self.modele(e, metin, None);
        }
        if p != Parsed::Stop && self.mesgul.load(Ordering::SeqCst) {
            return MESGUL.into();
        }
        *kilit(&self.yarim) = None;
        match self.calistir(e, p) {
            Ok(s) => s,
            Err(Error::Stopped) => "Durduruldu. Devam etmek için tepsi menüsünü kullan.".into(),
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

    fn modele(&mut self, e: &Arc<Engine>, metin: &str, saglayici: Option<Saglayici>) -> String {
        if metin.trim().is_empty() {
            return "Ne yapmamı istersin?".into();
        }
        // Skydive benzeri aninda yonlendirme: calisan gorev varsa kesip yeni istege gecer.
        if self.mesgul.load(Ordering::SeqCst) {
            self.ui.say("Yeni yöne geçiliyor…");
            self.havuz.kapat();
            let bas = Instant::now();
            while self.mesgul.load(Ordering::SeqCst) && bas.elapsed() < Duration::from_millis(900) {
                std::thread::sleep(Duration::from_millis(20));
            }
            if self.mesgul.load(Ordering::SeqCst) {
                return MESGUL.into();
            }
        }
        if self.stop.state() == GuardState::Stopped {
            return "Durduruldu. Devam etmek için tepsi menüsünü kullan.".into();
        }
        let onceki = kilit(&self.yarim)
            .take()
            .filter(|(s, t)| t.elapsed() < Duration::from_secs(25) && !s.contains(": "))
            .map(|(s, _)| s);
        let (istek, karar) = tamamla(onceki, metin);
        if let Some(k) = veri_klasoru() {
            karar_yaz(&k.join("kararlar.jsonl"), &istek, &karar);
        }
        match karar {
            Karar::Sor(soru) => {
                *kilit(&self.yarim) = Some((istek, Instant::now()));
                soru.into()
            }
            Karar::Model { seviye, ekran, .. } => {
                self.numaralari_kaldir();
                self.kayit = None;
                // Onde pencere yoksa model masaustunden baslar.
                let _ = self.one_birak();
                self.mesgul.store(true, Ordering::SeqCst);
                let bitir = Birak(self.mesgul.clone());
                let (e, ui, stop, yarim) = (e.clone(), self.ui.clone(), self.stop.clone(), self.yarim.clone());
                let havuz = self.havuz.clone();
                let sohbet = self.sohbet.clone();
                let gecmis = kilit(&sohbet).baglam_metni();
                let is = baslat("gorev", move || {
                    let _bitir = bitir;
                    let g = Gorev { istek, gecmis, saglayici, seviye, ekran };
                    let bas = Instant::now();
                    let son = model::yurut_havuzla(&havuz, &e, &stop, &g, &|m| ui.say(m));
                    if let Some(k) = veri_klasoru() {
                        sonuc_yaz(&k.join("kararlar.jsonl"), &son, bas.elapsed());
                    }
                    let (metin, soru) = cevap(&e, son);
                    kilit(&sohbet).ekle(&g.istek, &metin);
                    crate::gecmis::kaydet("model", &g.istek, &metin, bas.elapsed(), &[]);
                    if soru {
                        *kilit(&yarim) = Some((g.istek, Instant::now()));
                    }
                    ui.notify(&metin);
                });
                match is {
                    Ok(()) => format!("{} modele verildi.", if seviye == Seviye::Kolay { "Hızlı" } else { "Güçlü" }),
                    Err(x) => x.to_string(),
                }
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
        crate::gecmis::kaydet("aninda", &ozet, &ozet, bas.elapsed(), &yedek);
        Ok(ozet)
    }

    fn numaralari_kaldir(&mut self) {
        if self.numarali.take().is_some() {
            self.ui.hide_numbers();
        }
    }
}

const MESGUL: &str = "Önceki iş sürüyor. Durdurmak için iki kez Esc'ye bas.";

struct Birak(Arc<AtomicBool>);
impl Drop for Birak {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

fn kilit<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|x| x.into_inner())
}

/// Kullaniciya gosterilecek metin ve bunun bir soru olup olmadigi.
fn cevap(e: &Engine, s: Son) -> (String, bool) {
    match s {
        Son::Tamam(m) if e.mode() == Mode::DryRun => (format!("Deneme modu, hiçbir şeye dokunulmadı. {m}"), false),
        Son::Tamam(m) | Son::Olmadi(m) => (m, false),
        Son::Soru(m) => (m, true),
        Son::Durduruldu => ("Durduruldu. Devam etmek için tepsi menüsünü kullan.".into(), false),
    }
}

/// Cubuk acmadan tek istek; karar cubuktakiyle aynidir.
pub fn tek_gorev(c: &Cekirdek, metin: &str) -> String {
    let (saglayici, istek) = model::onek(metin).map_or((None, metin), |(s, m)| (Some(s), m));
    match karar_ver(istek) {
        Karar::Sor(s) => s.into(),
        Karar::Model { seviye, ekran, neden } => {
            println!("karar: {seviye:?}, {ekran:?} ({neden})");
            let g = Gorev { istek: istek.into(), gecmis: String::new(), saglayici, seviye, ekran };
            cevap(&c.engine, model::yurut(&c.engine, &c.stop, &g, &|m| println!("{m}"))).0
        }
    }
}

/// Bir istek icin en cok bir kez sorulur; cevaptan sonra hala belirsizse guclu model ilgilenir.
fn tamamla(yarim: Option<String>, metin: &str) -> (String, Karar) {
    let Some(once) = yarim else { return (metin.into(), karar_ver(metin)) };
    let istek = format!("{once}: {metin}");
    let karar = match karar_ver(&istek) {
        Karar::Sor(_) => {
            Karar::Model { seviye: Seviye::Zor, ekran: karar::Ekran::Liste, neden: "cevap da belirsiz" }
        }
        k => k,
    };
    (istek, karar)
}

/// Kararin isabetini olcmek icin; istegin metni yazilmaz. Yazilamazsa is aksamaz.
fn karar_yaz(yol: &Path, istek: &str, k: &Karar) {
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
        let _ = writeln!(f, r#"{{"zaman":{zaman},"sozcuk":{n},"karar":"{sonuc}","neden":"{neden}"}}"#);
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
        Son::Durduruldu => "durduruldu",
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

    fn oge(no: u32, name: &str) -> Element {
        Element {
            no, role: "button".into(), name: name.into(), value: None,
            rect: Rect { x: 0, y: 0, w: 9, h: 9 }, enabled: true, focused: false, password: false,
            hwnd: 1, runtime_id: vec![no as i32], acts: vec![],
        }
    }

    #[test]
    fn bir_kez_sorulur_sonra_modele_gider() {
        let (i, k) = tamamla(None, "bunu sil");
        assert!(matches!(k, Karar::Sor(_)));
        let (i, k) = tamamla(Some(i), "eski rapor dosyasını");
        assert_eq!(i, "bunu sil: eski rapor dosyasını");
        assert!(matches!(k, Karar::Model { seviye: Seviye::Zor, .. }));
        assert!(matches!(tamamla(Some("şunu yap".into()), "şey").1, Karar::Model { seviye: Seviye::Zor, .. }));
    }

    #[test]
    fn karar_kaydinda_istek_metni_yok() {
        let yol = std::env::temp_dir().join(format!("ajan-karar-{}.jsonl", std::process::id()));
        karar_yaz(&yol, "gizli cümle", &karar_ver("gizli cümle"));
        let s = std::fs::read_to_string(&yol).unwrap();
        let _ = std::fs::remove_file(&yol);
        assert!(s.contains("\"sozcuk\":2") && !s.contains("gizli"), "{s}");
    }

    #[test]
    fn ad_once_tam_sonra_parca_eslesir() {
        let l = [oge(1, "Kaydet"), oge(2, "Farklı Kaydet"), oge(3, "İptal"), oge(4, "Farklı Aç")];
        assert_eq!(adla_bul(&l, "kaydet"), [1]);
        assert_eq!(adla_bul(&l, "İPTAL"), [3]);
        assert_eq!(adla_bul(&l, "farklı"), [2, 4]);
        assert!(adla_bul(&l, "yok").is_empty() && adla_bul(&l, " ").is_empty());
    }
}
