//! Mikrofon dugmesi: dinler, yaziya cevirir ve yazilmis istek gibi cubuga verir.
//! Ajan sesli konusmaz; kullaniciyla yalniz yazili olarak iletisim kurar. Ses kaydi diske yazilmaz.
use arayuz::Ui;
use guvenlik::fold;
use ortak::{GuardState, StopToken};
use ses::kayit::{dinle_bitirilebilir, Ayar};
use ses::yazi::{bul, Yazici};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Kullanici "dur" / "iptal" dediginde calisan gorevi aninda kesmek icin kontrol.
pub fn dur_komutu_mu(metin: &str) -> bool {
    let f = fold(metin);
    let temiz = f.trim_matches(|c: char| !c.is_alphanumeric() && !c.is_whitespace()).trim();
    matches!(temiz, "dur" | "durdur" | "iptal" | "iptal et" | "birak" | "kes" | "stop" | "cancel")
}

/// Surekli dinleme (sohbet) modunu sesle kapatma komutlari.
pub fn sohbet_kapat_komutu_mu(metin: &str) -> bool {
    let f = fold(metin);
    let temiz = f.trim_matches(|c: char| !c.is_alphanumeric() && !c.is_whitespace()).trim();
    matches!(
        temiz,
        "sohbeti kapat" | "sohbeti bitir" | "dinlemeyi kapat" | "dinlemeyi durdur" | "sessiz ol" | "sus"
    )
}

/// Uyandirma sozcugu tanimliysa metnin basindan (istege bagli "hey/alo" ile) ayirir.
/// Eslesmezse `None` doner (cevre konusmasi yok sayilir).
pub fn uyandirma_ayikla(metin: &str, uyandirma: Option<&str>) -> Option<String> {
    let Some(ham_uy) = uyandirma.map(str::trim).filter(|s| !s.is_empty()) else {
        return Some(metin.trim().to_string());
    };
    let uy = fold(ham_uy);
    if uy.is_empty() {
        return Some(metin.trim().to_string());
    }
    // Orijinal metni noktalama/bosluktan ayirarak sozcuk baslangic indeksleriyle tara.
    let mut parcalar: Vec<(usize, usize, String)> = Vec::new();
    let mut i = 0;
    let bytes = metin.as_bytes();
    while i < bytes.len() {
        let ch = metin[i..].chars().next()?;
        if ch.is_alphanumeric() {
            let bas = i;
            while i < bytes.len() {
                let c = metin[i..].chars().next()?;
                if !c.is_alphanumeric() {
                    break;
                }
                i += c.len_utf8();
            }
            parcalar.push((bas, i, fold(&metin[bas..i])));
        } else {
            i += ch.len_utf8();
        }
    }
    let uy_parcalari: Vec<&str> = uy.split_whitespace().collect();
    if parcalar.len() < uy_parcalari.len() {
        return None;
    }
    let baslangic = if matches!(parcalar[0].2.as_str(), "hey" | "alo" | "merhaba") { 1 } else { 0 };
    if parcalar.len() < baslangic + uy_parcalari.len() {
        return None;
    }
    for (k, beklenen) in uy_parcalari.iter().enumerate() {
        if parcalar[baslangic + k].2 != *beklenen {
            return None;
        }
    }
    let son_idx = parcalar[baslangic + uy_parcalari.len() - 1].1;
    let kalan = metin[son_idx..]
        .trim_start_matches(|c: char| c.is_whitespace() || matches!(c, ',' | ':' | '.' | '!' | '?' | ';' | '-'))
        .trim();
    if kalan.is_empty() {
        None
    } else {
        Some(kalan.to_string())
    }
}

/// Whisper modeli bu kadar sure bosta kalirsa VRAM bosaltilir (~1,8 GB).
const VRAM_UYKU_SURESI: Duration = Duration::from_secs(900);

pub struct Ses {
    dinliyor: AtomicBool,
    sohbet: AtomicBool,
    iptal: Arc<AtomicBool>,
    bitir: Arc<AtomicBool>,
    /// Ilk kullanimda yuklenir (~0,5 sn, ~600 MB bellek).
    yazici: Mutex<Option<Yazici>>,
    /// Whisper'in son kullanildigi an (bosta kalinca VRAM bosaltmak icin).
    son_kullanim: Mutex<Option<Instant>>,
}

impl Ses {
    pub fn new() -> Self {
        Ses {
            dinliyor: AtomicBool::new(false),
            sohbet: AtomicBool::new(false),
            iptal: Arc::default(),
            bitir: Arc::default(),
            yazici: Mutex::new(None),
            son_kullanim: Mutex::new(None),
        }
    }

    pub fn dinliyor(&self) -> bool {
        self.dinliyor.load(Ordering::SeqCst)
    }

    /// Whisper modelini arka planda onceden yukler (ilk sesli komutta gecikme olmasin).
    pub fn onceden_yukle(&self) {
        let yuklu = {
            let mut y = self.yazici.lock().unwrap_or_else(|x| x.into_inner());
            if y.is_none() {
                if let Some((dll, model)) = bul() {
                    if let Ok(w) = Yazici::yukle(&dll, &model) {
                        *y = Some(w);
                    }
                }
            }
            y.is_some()
        };
        if yuklu {
            *self.son_kullanim.lock().unwrap_or_else(|x| x.into_inner()) = Some(Instant::now());
        }
    }

    /// Whisper yukluyse, aktif dinleme/sohbet yoksa ve 15 dakikadir kullanilmadiysa
    /// modeli bellekten dusurerek ~1,8 GB VRAM bosaltir; sonraki sesli komutta otomatik yuklenir.
    pub fn vram_uyut_gerekirse(&self) {
        if self.dinliyor() || self.sohbet.load(Ordering::SeqCst) {
            return;
        }
        let bosta_eski = {
            let son = self.son_kullanim.lock().unwrap_or_else(|x| x.into_inner());
            matches!(*son, Some(t) if t.elapsed() >= VRAM_UYKU_SURESI)
        };
        if !bosta_eski {
            return;
        }
        let mut y = match self.yazici.try_lock() {
            Ok(g) => g,
            Err(std::sync::TryLockError::Poisoned(p)) => p.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => return,
        };
        if y.is_none() || self.dinliyor() || self.sohbet.load(Ordering::SeqCst) {
            return;
        }
        let hala_eski = {
            let son = self.son_kullanim.lock().unwrap_or_else(|x| x.into_inner());
            matches!(*son, Some(t) if t.elapsed() >= VRAM_UYKU_SURESI)
        };
        if hala_eski {
            *y = None;
            drop(y);
            *self.son_kullanim.lock().unwrap_or_else(|x| x.into_inner()) = None;
        }
    }

    pub fn sus(&self) {
        self.iptal.store(true, Ordering::SeqCst);
        self.bitir.store(false, Ordering::SeqCst);
    }

    pub fn sohbet_ac_kapat(
        self: &Arc<Self>,
        ui: &Ui,
        stop: &StopToken,
        mesgul: &Arc<AtomicBool>,
        isler: &Sender<(String, bool)>,
    ) {
        if self.sohbet.load(Ordering::SeqCst) {
            self.sohbet_kapat(ui);
        } else {
            self.sohbet_baslat(ui, stop, mesgul, isler);
        }
    }

    /// API'siz eller serbest surekli dinleme dongusunu baslatir.
    pub fn sohbet_baslat(
        self: &Arc<Self>,
        ui: &Ui,
        stop: &StopToken,
        mesgul: &Arc<AtomicBool>,
        isler: &Sender<(String, bool)>,
    ) {
        if self.sohbet.swap(true, Ordering::SeqCst) {
            return;
        }
        ui.set_chat_mode(true);
        ui.say("Sürekli dinleme açık. Konuşabilirsin; kapatmak için \"sohbeti kapat\" de.");
        let (s, u, stop, mesgul, isler) =
            (self.clone(), ui.clone(), stop.clone(), mesgul.clone(), isler.clone());
        let ok = std::thread::Builder::new().name("sohbet".into()).spawn(move || {
            let ayar = Ayar { baslama_bekle: Duration::from_secs(60), ..Ayar::default() };
            while s.sohbet.load(Ordering::SeqCst) && stop.state() != GuardState::Stopped {
                // Gorev surerken mikrofon acilmaz.
                if mesgul.load(Ordering::SeqCst)
                    || s.dinliyor.load(Ordering::SeqCst)
                    || stop.state() != GuardState::Ready
                {
                    std::thread::sleep(Duration::from_millis(80));
                    continue;
                }
                if s.dinliyor.swap(true, Ordering::SeqCst) {
                    continue;
                }
                s.iptal.store(false, Ordering::SeqCst);
                s.bitir.store(false, Ordering::SeqCst);
                let iptal = s.iptal.clone();
                let bitir = s.bitir.clone();
                let pcm = dinle_bitirilebilir(
                    &ayar,
                    &|| bitir.load(Ordering::SeqCst),
                    &|| {
                        iptal.load(Ordering::SeqCst)
                            || !s.sohbet.load(Ordering::SeqCst)
                            || stop.state() == GuardState::Stopped
                    },
                );
                let sonuc = match pcm {
                    Ok(Some(pcm)) => {
                        u.say("Yazıya çevriliyor…");
                        s.yaziya_cevir(&pcm)
                    }
                    Ok(None) => Ok(String::new()),
                    Err(e) => Err(e),
                };
                s.dinliyor.store(false, Ordering::SeqCst);
                if !s.sohbet.load(Ordering::SeqCst) || stop.state() == GuardState::Stopped {
                    break;
                }
                match sonuc {
                    Ok(m) if m.is_empty() => {}
                    Ok(m) if dur_komutu_mu(&m) => {
                        stop.stop();
                        s.sohbet_kapat(&u);
                        u.notify("Durduruldu.");
                        break;
                    }
                    Ok(m) if sohbet_kapat_komutu_mu(&m) => {
                        s.sohbet_kapat(&u);
                        break;
                    }
                    Ok(m) => {
                        let uy = crate::ayarlar::Ayarlar::yukle().uyandirma;
                        let Some(komut) = uyandirma_ayikla(&m, uy.as_deref()) else {
                            // Uyandirma sozcugu gecmedi: cevre konusmasi yok sayilir.
                            continue;
                        };
                        if dur_komutu_mu(&komut) {
                            stop.stop();
                            s.sohbet_kapat(&u);
                            u.notify("Durduruldu.");
                            break;
                        }
                        if sohbet_kapat_komutu_mu(&komut) {
                            s.sohbet_kapat(&u);
                            break;
                        }
                        u.say(&format!("Duydum: {komut}"));
                        if isler.send((komut, true)).is_err() {
                            break;
                        }
                        // Cubuk is parcaciginin gorevi almasi icin kisa bekleme.
                        std::thread::sleep(Duration::from_millis(250));
                    }
                    Err(e) => {
                        u.notify(&e);
                        std::thread::sleep(Duration::from_secs(2));
                    }
                }
            }
            s.sohbet.store(false, Ordering::SeqCst);
            u.set_chat_mode(false);
        });
        if ok.is_err() {
            self.sohbet.store(false, Ordering::SeqCst);
            ui.set_chat_mode(false);
        }
    }

    pub fn sohbet_kapat(&self, ui: &Ui) {
        let acikti = self.sohbet.swap(false, Ordering::SeqCst);
        self.iptal.store(true, Ordering::SeqCst);
        ui.set_chat_mode(false);
        if acikti {
            ui.say("Sürekli dinleme kapatıldı.");
        }
    }
    /// Dinliyorsa iptal eder; degilse dinlemeye baslar.
    pub fn dinle_ya_da_birak(self: &Arc<Self>, ui: &Ui, stop: &StopToken, isler: &Sender<(String, bool)>) {
        if self.dinliyor.load(Ordering::SeqCst) {
            self.iptal.store(true, Ordering::SeqCst);
            return;
        }
        self.basili_baslat(ui, stop, isler);
    }

    /// Dinlemeye baslar (zaten dinliyorsa islem yapmaz).
    pub fn basili_baslat(self: &Arc<Self>, ui: &Ui, stop: &StopToken, isler: &Sender<(String, bool)>) {
        if self.dinliyor.swap(true, Ordering::SeqCst) {
            return;
        }
        self.iptal.store(false, Ordering::SeqCst);
        self.bitir.store(false, Ordering::SeqCst);
        let (s, ui, stop, isler) = (self.clone(), ui.clone(), stop.clone(), isler.clone());
        let is = std::thread::Builder::new().name("dinle".into()).spawn(move || {
            ui.say("Dinliyorum…");
            let sonuc = s.duy(&ui, &stop);
            s.dinliyor.store(false, Ordering::SeqCst);
            match sonuc {
                Ok(metin) if dur_komutu_mu(&metin) => {
                    stop.stop();
                    ui.notify("Durduruldu.");
                }
                Ok(metin) => {
                    ui.say(&format!("Duydum: {metin}"));
                    let _ = isler.send((metin, true));
                }
                Err(e) => ui.notify(&e),
            }
        });
        if is.is_err() {
            self.dinliyor.store(false, Ordering::SeqCst);
        }
    }

    /// Basili tutma birakilinca kaydi sessizlik beklemeden bitirip yaziya cevirir.
    pub fn basili_bitir(&self) {
        if self.dinliyor.load(Ordering::SeqCst) {
            self.bitir.store(true, Ordering::SeqCst);
        }
    }

    fn duy(&self, ui: &Ui, stop: &StopToken) -> Result<String, String> {
        let iptal = self.iptal.clone();
        let bitir = self.bitir.clone();
        let pcm = dinle_bitirilebilir(
            &Ayar::default(),
            &|| bitir.load(Ordering::SeqCst),
            &|| iptal.load(Ordering::SeqCst) || stop.state() == GuardState::Stopped,
        )?;
        let Some(pcm) = pcm else {
            return Err(if self.iptal.load(Ordering::SeqCst) { "Dinleme bırakıldı." } else { "Ses duyulmadı." }.into());
        };
        ui.say("Yazıya çevriliyor…");
        let metin = self.yaziya_cevir(&pcm)?;
        if metin.is_empty() {
            return Err("Anlayamadım, yeniden dener misin?".into());
        }
        Ok(metin)
    }

    fn yaziya_cevir(&self, pcm: &[f32]) -> Result<String, String> {
        *self.son_kullanim.lock().unwrap_or_else(|x| x.into_inner()) = Some(Instant::now());
        let mut y = self.yazici.lock().unwrap_or_else(|x| x.into_inner());
        if y.is_none() {
            let (dll, model) = bul().ok_or("Ses modeli ya da ajan_ses.dll bulunamadı.")?;
            *y = Some(Yazici::yukle(&dll, &model)?);
        }
        let sonuc =
            y.as_mut().map_or(Ok(String::new()), |y| y.yaziya(pcm).map(|m| crate::sozluk::duzelt(&m)));
        drop(y);
        *self.son_kullanim.lock().unwrap_or_else(|x| x.into_inner()) = Some(Instant::now());
        sonuc
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dur_komutu_taninir() {
        for s in ["dur", "Dur!", "DURDUR.", "iptal", "İptal et", "bırak", "stop", "  dur  "] {
            assert!(dur_komutu_mu(s), "{s}");
        }
        for s in ["durum ne", "müziği durdur", "durdurma düğmesine bas", "not defterini aç"] {
            assert!(!dur_komutu_mu(s), "{s}");
        }
    }

    #[test]
    fn sohbet_kapat_taninir() {
        for s in ["sohbeti kapat", "Sohbeti bitir.", "Dinlemeyi kapat!", "sessiz ol", "sus"] {
            assert!(sohbet_kapat_komutu_mu(s), "{s}");
        }
        for s in ["sohbet aç", "not defterini kapat"] {
            assert!(!sohbet_kapat_komutu_mu(s), "{s}");
        }
    }

    #[test]
    fn uyandirma_sozcugu_ayiklanir() {
        assert_eq!(uyandirma_ayikla("not defterini aç", None), Some("not defterini aç".into()));
        assert_eq!(
            uyandirma_ayikla("Ajan, not defterini aç", Some("ajan")),
            Some("not defterini aç".into())
        );
        assert_eq!(
            uyandirma_ayikla("Hey ajan: aşağı kaydır", Some("ajan")),
            Some("aşağı kaydır".into())
        );
        assert_eq!(uyandirma_ayikla("odadaki başka konuşma", Some("ajan")), None);
        assert_eq!(uyandirma_ayikla("ajan", Some("ajan")), None);
    }

    #[test]
    fn vram_uyut_yuklu_degilken_guvenli() {
        let ses = Ses::new();
        ses.vram_uyut_gerekirse();
        *ses.son_kullanim.lock().unwrap() = Some(Instant::now() - Duration::from_secs(1000));
        ses.vram_uyut_gerekirse();
        assert!(ses.yazici.lock().unwrap().is_none());
    }
}
