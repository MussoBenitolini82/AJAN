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

    pub fn look(&self, t: &LookTiming, elements: usize, unchanged: bool) {
        self.write(json!({"olay":"bak","yakala_ms":t.capture_ms,"liste_ms":t.list_ms,"ms":t.total_ms,
            "oge":elements,"degismedi":unchanged}));
    }

    pub fn step(&self, s: &StepResult) {
        self.write(json!({"olay":"adim","tur":s.kind,"sonuc":code(&s.status),"ms":s.ms}));
    }

    pub fn batch(&self, steps: usize, settle_ms: u64, total_ms: u64) {
        self.write(json!({"olay":"eylem","adim":steps,"durulma_ms":settle_ms,"ms":total_ms}));
    }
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
