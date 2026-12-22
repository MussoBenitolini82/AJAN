//! JSONL sure gunlugu. Metin, deger, baslik ve goruntu ASLA yazilmaz.
use crate::{lock, LookTiming, StepResult, StepStatus};
use ortak::Error;
use serde_json::{json, Value};
use std::fs::File;
use std::io::Write;
use std::path::Path;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

pub(crate) struct Log(Option<Mutex<File>>);

impl Log {
    pub fn open(path: Option<&Path>) -> Self {
        let file = path.and_then(|p| {
            if let Some(dir) = p.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            File::options()
                .create(true)
                .append(true)
                .open(p)
                .map_err(|e| eprintln!("gunluk acilamadi: {e}"))
                .ok()
        });
        Log(file.map(Mutex::new))
    }

    fn write(&self, mut v: Value) {
        let Some(f) = &self.0 else { return };
        let t = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
        v["t"] = json!(t);
        let _ = lock(f).write_all(format!("{v}\n").as_bytes());
    }

    pub fn look(&self, t: &LookTiming, elements: usize, listed: &str, unchanged: bool) {
        self.write(json!({"olay":"bak","yakala_ms":t.capture_ms,"liste_ms":t.list_ms,"ms":t.total_ms,
            "oge":elements,"liste":listed,"degismedi":unchanged}));
    }

    /// `again`: motor hedefi kendi icinde yeniledi ya da onceki bakisi kabul etti.
    pub fn step(&self, s: &StepResult, again: bool) {
        let mut v = json!({"olay":"adim","tur":s.kind,"sonuc":code(&s.status),"ms":s.ms});
        if let StepStatus::Failed(Error::Stale(m)) = &s.status {
            v["neden"] = json!(reason(m).code());
        }
        if again {
            v["yenilendi"] = json!(true);
        }
        self.write(v);
    }

    /// Tekrar freninin karari; yalniz sabit kod.
    pub fn fren(&self, kod: &'static str) {
        self.write(json!({"olay":"fren","fren":kod}));
    }

    pub fn batch(&self, steps: usize, settle_ms: u64, total_ms: u64) {
        self.write(json!({"olay":"eylem","adim":steps,"durulma_ms":settle_ms,"ms":total_ms}));
    }
}

/// "eski" hatasinin nedeni. Metnin kendisi baslik tasiyabilir; gunluge yalniz sabit kod gider.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reason {
    Id,
    WindowMoved,
    WindowGone,
    NotFront,
    Covered,
    FocusElsewhere,
    ElementGone,
    ElementChanged,
    ElementMoved,
    Point,
    Confirm,
    AfterStep,
    TextNotSeen,
    Other,
}
impl Reason {
    pub fn code(self) -> &'static str {
        match self {
            Reason::Id => "ekran_id",
            Reason::WindowMoved => "pencere_tasindi",
            Reason::WindowGone => "pencere_degisti",
            Reason::NotFront => "onde_degil",
            Reason::Covered => "ustu_ortulu",
            Reason::FocusElsewhere => "odak_baska",
            Reason::ElementGone => "oge_yok",
            Reason::ElementChanged => "oge_degisti",
            Reason::ElementMoved => "oge_oynadi",
            Reason::Point => "nokta",
            Reason::Confirm => "onayda_degisti",
            Reason::AfterStep => "onceki_adim",
            Reason::TextNotSeen => "metin_gorunmedi",
            Reason::Other => "diger",
        }
    }
}

/// Ozelden genele: ilk eslesen kazanir.
const REASONS: [(&str, Reason); 37] = [
    ("onay beklerken", Reason::Confirm),
    ("onay nedeni", Reason::Confirm),
    ("ekrani_gor", Reason::Id),
    ("gecerli son ekran degil", Reason::Id),
    ("ekran_id", Reason::Id),
    ("bu bakista pencere yok", Reason::Id),
    ("onceki adim", Reason::AfterStep),
    ("metin gonderildi", Reason::TextNotSeen),
    ("pencere tasindi", Reason::WindowMoved),
    ("pencere onde degil", Reason::NotFront),
    ("ondeki pencere degisti", Reason::NotFront),
    ("iletisim kutusu acik", Reason::Covered),
    ("ustunde baska bir pencere", Reason::Covered),
    ("noktadaki pencere degisti", Reason::Covered),
    ("odak baska", Reason::FocusElsewhere),
    ("odakta oge yok", Reason::FocusElsewhere),
    ("oge artik yok", Reason::ElementGone),
    ("oge artik ekranda yok", Reason::ElementGone),
    ("oge artik gorunmuyor", Reason::ElementGone),
    ("oge ekranda gorunmuyor", Reason::ElementGone),
    ("oge yok", Reason::ElementGone),
    ("yerinden oynadi", Reason::ElementMoved),
    ("oge degisti", Reason::ElementChanged),
    ("adi veya turu degismis", Reason::ElementChanged),
    ("ayni kimlikte", Reason::ElementChanged),
    ("kimligi yok", Reason::ElementChanged),
    ("nokta pencerenin disinda", Reason::Point),
    ("noktada ne oldugu", Reason::Point),
    ("nokta yok", Reason::Point),
    ("pencere baska bir surece", Reason::WindowGone),
    ("pencere artik baska", Reason::WindowGone),
    ("pencere bakarken", Reason::WindowGone),
    ("pencere dogrulanamadi", Reason::WindowGone),
    ("pencere kapanmis", Reason::WindowGone),
    ("pencere gizlenmis", Reason::WindowGone),
    ("henuz listelenmedi", Reason::WindowGone),
    ("pencere yok", Reason::WindowGone),
];

pub(crate) fn reason(message: &str) -> Reason {
    REASONS.iter().find(|(s, _)| message.contains(s)).map_or(Reason::Other, |x| x.1)
}

fn code(s: &StepStatus) -> &'static str {
    match s {
        StepStatus::Done => "tamam",
        StepStatus::Planned => "plan",
        StepStatus::Skipped => "atlandi",
        StepStatus::Failed(e) => match e {
            Error::Stopped => "durduruldu",
            Error::Paused => "duraklatildi",
            Error::Stale(_) => "eski",
            Error::Blocked(_) => "engellendi",
            Error::Denied => "onaysiz",
            Error::NotFound(_) => "yok",
            Error::Unsupported(_) => "desteksiz",
            Error::Timeout => "zaman_asimi",
            Error::Os(_) => "windows",
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Kaynaktaki her "eski" metninin bir kodu olmali; yeni metin eklenip burasi unutulmasin.
    #[test]
    fn her_eski_nedeninin_kodu_var() {
        let mut n = 0;
        for src in [
            include_str!("lib.rs"),
            include_str!("eylem.rs"),
            include_str!("mcp.rs"),
            include_str!("../../ogeler/src/uia.rs"),
            include_str!("../../ogeler/src/pencere.rs"),
        ] {
            for part in src.split("Error::Stale(").skip(1) {
                let part = part.strip_prefix("format!(").unwrap_or(part);
                let Some(text) = part.strip_prefix('"').and_then(|p| p.split('"').next()) else { continue };
                assert_ne!(reason(text), Reason::Other, "{text}");
                n += 1;
            }
        }
        assert!(n > 40, "{n}");
        assert_eq!(reason("bilinmeyen"), Reason::Other);
        assert_eq!(reason("onay beklerken hedef degisti; onay gecersiz"), Reason::Confirm);
    }
}
