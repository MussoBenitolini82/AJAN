//! Terminal araci: komutu siniflandirir, gerekirse onay ister, sureli ve durdurulabilir calistirir.
use crate::metin::escape;
use crate::{Cancel, Engine, CANCELLED};
use ortak::*;
use serde_json::{Map, Value};
use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

/// Model oturumunun kendi siniriyla ayni.
const EN_UZUN: Duration = Duration::from_secs(300);
const YOKLAMA: Duration = Duration::from_millis(50);
/// Komut bittikten sonra, arkada kalan bir alt surec boruyu acik tutuyorsa en cok bu kadar beklenir.
const BORU_PAYI: Duration = Duration::from_millis(1500);
const EN_UZUN_KOMUT: usize = 1000;
const EN_COK_CIKTI: usize = 7000;
const EN_COK_HATA: usize = 1500;

/// Kimlik/anahtar tasiyan bilinen dosya ve klasorler.
pub(crate) fn hassas_yol_mu(yol: &str) -> bool {
    let mut low = yol.to_lowercase().replace('/', "\\");
    // `Local\\Ajan` ve `Local\.\Ajan` da ayni klasordur.
    while low.contains("\\\\") || low.contains("\\.\\") {
        low = low.replace("\\.\\", "\\").replace("\\\\", "\\");
    }
    const ENGEL: &[&str] = &[
        "\\.env", ".ssh\\", "id_rsa", "id_ed25519", "id_ecdsa", "credentials", "secrets", "login data",
        "cookies", "web data", "ntds.dit", ".pem", ".pfx", ".key", "wallet", "config\\sam",
        "logins.json", "key3.db", "key4.db", ".kdbx", ".npmrc", ".pypirc", ".netrc", "_netrc", ".aws\\", ".gnupg\\", ".ppk",
        ".p12", ".jks", ".keystore", "consolehost_history", ".docker\\config.json", ".kube\\config", "auth.json",
        // Ajan'in ayarlari (API anahtarlari), pano ve komut gecmisi.
        "\\appdata\\local\\ajan\\",
    ];
    low.starts_with(".env") || low.ends_with(".ssh") || ENGEL.iter().any(|k| low.contains(k))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum KomutRisk {
    /// Onaysiz calisir; icindeki metin calistirilacak komuttur.
    SaltOkunur(String),
    OnayGerekli,
    Yasak,
}

pub(crate) fn komut_sinifla(komut: &str, dizin: Option<&str>) -> KomutRisk {
    let t = komut.trim();
    if t.is_empty() {
        return KomutRisk::Yasak;
    }
    let low = t.to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ");
    const YASAK: &[&str] = &[
        "format c:", "format d:", "format e:", "rm -rf /", "rd /s /q c:\\", "del /f /s /q c:\\",
        "diskpart", "bcdedit", "cipher /w", "reg delete hklm", "shutdown /", "stop-computer",
    ];
    if YASAK.iter().any(|y| low.contains(y)) {
        return KomutRisk::Yasak;
    }
    salt_okunur(t, dizin).map_or(KomutRisk::OnayGerekli, KomutRisk::SaltOkunur)
}

/// Onay isteyen komut "onaysiz calis" acikken sorulmadan gecebilir mi? Yalniz klasor acan, bilgi okuyan ya da
/// bir belgeyi/uygulamayi acan duz komutlar; silen, kuran, ayar degistiren, betik calistiran her sey sorulur.
fn olagan_komut(t: &str, dizin: Option<&str>) -> bool {
    if t.contains(['\n', '\r']) || dizin.is_some_and(ag_yolu) {
        return false;
    }
    let mut parcalar = t.split('|').map(str::trim);
    let Some(bas) = parcalar.next() else { return false };
    let kalan: Vec<&str> = parcalar.collect();
    if !kalan.is_empty() {
        // Depo ayari program baslatabilir; git sorgusu boruyla gecmez.
        let git = bas.to_lowercase().starts_with("git");
        return !git && salt_okunur(bas, dizin).is_some() && kalan.iter().all(|p| suzgec(p));
    }
    let guvenli = |c: char| c.is_alphanumeric() || " -_.:\\/,".contains(c);
    if !t.chars().all(guvenli) {
        return false;
    }
    let s: Vec<&str> = t.split_whitespace().collect();
    let Some(ad) = s.first().map(|a| a.to_lowercase()) else { return false };
    let arg = &s[1..];
    // `..` ile gizli klasore cikilmasin; `hassas_hedef` yolu calisilan klasorle birlikte bakar.
    let yol = |a: &str| okunur_yol(a) && !a.starts_with(['-', '/']) && !hassas_hedef(a, dizin);
    match ad.as_str() {
        "mkdir" | "md" => !arg.is_empty() && arg.iter().all(|a| yol(a)),
        "get-date" | "ipconfig" | "systeminfo" | "tasklist" | "get-service" | "get-volume" | "get-psdrive" => arg.is_empty(),
        "test-path" => arg.len() == 1 && yol(arg[0]),
        "notepad" | "notepad.exe" | "explorer" | "explorer.exe" => {
            // Gezgin'e verilen dosya calistirilir, yalin ad (`powershell`) PATH'te aranir, uzantisiz yol
            // `kurulum.exe`yi bulur: yalniz klasor yolu gecer.
            let klasor = |a: &str| {
                let a = a.trim_end_matches(['\\', '/']);
                let kok = std::path::PathBuf::from(dizin.unwrap_or("."));
                let program = |u: &str| kok.join(format!("{a}.{u}")).exists();
                !a.rsplit(['\\', '/']).next().unwrap_or(a).contains('.')
                    && a.contains(['\\', '/', ':'])
                    && !kok.join(a).is_file()
                    && !["exe", "com", "bat", "cmd", "lnk", "vbs", "js", "msi", "ps1"].iter().any(|u| program(u))
            };
            arg.is_empty() || arg.len() == 1 && yol(arg[0]) && (ad.starts_with("notepad") || klasor(arg[0]))
        }
        _ => false,
    }
}

/// Borunun sag tarafinda yalniz siralayan, secen, sayan komutlar; dosya yolu ve betik blogu gecmez.
fn suzgec(p: &str) -> bool {
    let mut s = p.split_whitespace();
    let ad = s.next().unwrap_or("").to_lowercase();
    matches!(
        ad.as_str(),
        "sort" | "sort-object" | "select" | "select-object" | "measure" | "measure-object" | "ft" | "format-table" | "fl"
            | "format-list" | "group" | "group-object" | "out-string"
    ) && s.all(|a| a.chars().all(|c| c.is_alphanumeric() || "-_,*".contains(c)))
}

/// Yalniz bilinen, tek ve duz bir sorgu onaysiz gecer. Emin olunmayan her sey onaya gider:
/// PowerShell'de satir sonu, parantez, `$`, tirnak ve benzeri isaretler ikinci bir komut tasiyabilir.
fn salt_okunur(t: &str, dizin: Option<&str>) -> Option<String> {
    let guvenli = |c: char| c.is_alphanumeric() || " -_.:\\/*?=%+,~".contains(c);
    if !t.chars().all(guvenli) || dizin.is_some_and(ag_yolu) {
        return None;
    }
    let s: Vec<&str> = t.split(' ').filter(|p| !p.is_empty()).collect();
    let ad = s.first()?.to_lowercase();
    let arg = &s[1..];
    let ilk = arg.first().map(|a| a.to_lowercase());
    let tam = |beklenen: &str| arg.len() == 1 && ilk.as_deref() == Some(beklenen);
    let gecer = match ad.as_str() {
        "dir" | "ls" | "get-childitem" => arg.iter().all(|a| yol_guvenli(a)),
        "type" | "cat" | "get-content" => {
            // `-Wait` hic donmez.
            if arg.iter().any(|a| a.to_lowercase().starts_with("-w")) {
                return None;
            }
            if arg.is_empty() || !arg.iter().all(|a| okunur_yol(a) && !hassas_hedef(a, dizin)) {
                return None;
            }
            // PowerShell 5.1 BOM'suz UTF-8 dosyayi ANSI okur, Turkce harfler bozulur.
            let kodlu = arg.iter().any(|a| a.to_lowercase().starts_with("-e"));
            return Some(if kodlu { t.to_string() } else { format!("{t} -Encoding UTF8") });
        }
        // Uzak bilgisayar parametresi disaridan kimlik sorabilir.
        "get-process" => arg.iter().all(|a| !a.contains(':') && !a.to_lowercase().starts_with("-c")),
        // PowerShell'de `where` baska bir komutun takma adidir.
        "where" | "where.exe" => {
            return arg.iter().all(|a| yol_guvenli(a)).then(|| format!("where.exe {}", arg.join(" ")).trim_end().to_string());
        }
        "echo" => true,
        "whoami" => arg.iter().all(|a| a.starts_with('/')),
        "pwd" | "get-location" | "hostname" => arg.is_empty(),
        "nvidia-smi" => arg.iter().all(|a| {
            let a = a.to_lowercase();
            a == "-l" && arg.len() == 1 && s[1] == "-L" || a == "-q" || a.starts_with("--query-") || a.starts_with("--format=")
        }),
        "python" | "cargo" | "rustc" => tam("--version"),
        "ollama" => tam("list") || tam("ps"),
        // `git diff a b` depo disinda dosya icerigi basar.
        "git" if arg.iter().skip(1).any(|a| !a.starts_with('-') && hassas_hedef(a, dizin)) => false,
        "git" => return git_sorgusu(arg),
        _ => false,
    };
    gecer.then(|| t.to_string())
}

/// `\\sunucu\...`: acmak o sunucuya Windows kimligini gonderir. Aygit yollari (`\\.\`, `\\?\`, `\??\`) da buradadir.
pub(crate) fn ag_yolu(y: &str) -> bool {
    let y = y.trim_start().replace('/', "\\");
    y.starts_with("\\\\") || y.starts_with("\\??\\")
}

/// Surucu harfi disindaki `:` (Env:, HKLM:, dosya:akis) ve ag yolu gecmez. `C:dosya` da gecmez:
/// PowerShell onu calistigi klasorde arar, denetim baska yerde.
fn yol_guvenli(a: &str) -> bool {
    let kalan = match a.as_bytes() {
        [h, b':'] if h.is_ascii_alphabetic() => "",
        [h, b':', b'\\' | b'/', ..] if h.is_ascii_alphabetic() => &a[2..],
        _ => a,
    };
    !kalan.contains(':') && !a.split(',').any(ag_yolu)
}

/// Virgullu listenin her parcasi, calisilacak klasorle birlikte ve asil yola cevrilerek denetlenir.
/// Ag yolu verilmez: `canonicalize` sunucuya baglanirdi.
fn hassas_hedef(a: &str, dizin: Option<&str>) -> bool {
    let kok = dizin.map_or_else(|| std::env::current_dir().unwrap_or_default(), std::path::PathBuf::from);
    a.split(',').any(|p| {
        let goreli = match p.as_bytes() {
            [h, b':', ..] if h.is_ascii_alphabetic() => &p[2..],
            _ => p,
        };
        let tam = kok.join(p);
        hassas_yol_mu(goreli)
            || hassas_yol_mu(&tam.to_string_lossy())
            || std::fs::canonicalize(&tam).is_ok_and(|y| hassas_yol_mu(&y.to_string_lossy()))
    })
}

/// Icerik okuyan komutta yolun ne oldugu tam bilinmeli: joker ve kisa ad (`SSH~1`) onaya gider.
fn okunur_yol(a: &str) -> bool {
    yol_guvenli(a) && !a.contains(['*', '?', '~']) && !hassas_yol_mu(a)
}

/// `HEAD~1` gecer, kisa adli yol (`SSH~1\\x`) gecmez.
fn git_yolu(a: &str) -> bool {
    yol_guvenli(a) && !hassas_yol_mu(a) && !(a.contains('~') && a.contains(['\\', '/']))
}

fn git_sorgusu(arg: &[&str]) -> Option<String> {
    let (alt, kalan) = arg.split_first()?;
    let alt = alt.to_lowercase();
    const SECENEK: &[&str] = &[
        "--stat", "--shortstat", "--numstat", "--short", "--oneline", "--name-only", "--name-status", "--cached",
        "--staged", "--graph", "--all", "--decorate", "--porcelain", "--branch", "--patch", "--no-color", "--no-pager",
        "--merges", "--no-merges", "--reverse", "-s", "-b", "-n", "-p", "-w", "-sb", "--",
    ];
    let secenek_mi = |a: &str| {
        SECENEK.contains(&a)
            || ["--max-count=", "--since=", "--until=", "--author=", "-n"].iter().any(|o| a.starts_with(o))
            || a.len() > 1 && a[1..].bytes().all(|b| b.is_ascii_digit())
    };
    let gecer = match alt.as_str() {
        "status" | "diff" | "log" => {
            kalan.iter().all(|a| if a.starts_with('-') { secenek_mi(a) } else { git_yolu(a) })
        }
        // Secenek olmayan her sozcuk dal olusturur.
        "branch" => kalan
            .iter()
            .all(|a| matches!(*a, "-a" | "-r" | "-v" | "-vv" | "--all" | "--remotes" | "--list" | "--show-current" | "--no-color")),
        _ => false,
    };
    if !gecer {
        return None;
    }
    // Depo ayarindaki dis fark/metin cevirici programlar calistirilmasin.
    let ek = if matches!(alt.as_str(), "diff" | "log") { " --no-ext-diff --no-textconv" } else { "" };
    let son: String = kalan.iter().map(|a| format!(" {a}")).collect();
    Some(format!("git {alt}{ek}{son}"))
}

/// Onayda gorunen metin; satirlar korunur, gorunmez isaretler acik yazilir.
fn onay_metni(komut: &str, dizin: Option<&str>) -> String {
    let satirlar: Vec<String> = komut.lines().map(crate::metin::line).collect();
    let yer = match dizin {
        Some(d) => crate::metin::line(d),
        None => format!("{} (Ajan'ın klasörü)", std::env::current_dir().map_or("?".into(), |d| d.display().to_string())),
    };
    format!("PowerShell komutu:\n{}\n\nÇalışacağı klasör:\n{yer}", satirlar.join("\n"))
}

pub(crate) fn calistir(engine: &Engine, args: &Map<String, Value>, cancel: &Cancel) -> Result<(String, bool)> {
    for k in args.keys() {
        if !matches!(k.as_str(), "komut" | "dizin") {
            return Err(Error::Unsupported(format!("komut_calistir: bilinmeyen alan {k}")));
        }
    }
    let metin = |ad: &str| match args.get(ad) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.trim()).filter(|s| !s.is_empty())),
        Some(_) => Err(Error::Unsupported(format!("komut_calistir: {ad} metin olmalı"))),
    };
    let komut = metin("komut")?.ok_or_else(|| Error::Unsupported("komut_calistir: komut gerekli".into()))?;
    let dizin = metin("dizin")?;
    if komut.chars().count() > EN_UZUN_KOMUT {
        return Err(Error::Unsupported(format!("komut_calistir: komut en çok {EN_UZUN_KOMUT} karakter olabilir")));
    }
    if komut.contains('\0') || dizin.is_some_and(|d| d.contains('\0')) {
        return Err(Error::Unsupported("komut_calistir: geçersiz karakter".into()));
    }
    let (calisacak, onayli) = match komut_sinifla(komut, dizin) {
        KomutRisk::Yasak => return Err(Error::Blocked("Güvenlik: bu sistem komutu engellendi.".into())),
        KomutRisk::SaltOkunur(k) => (k, false),
        KomutRisk::OnayGerekli => (komut.to_string(), true),
    };
    let klasor_yok = || dizin.filter(|d| !std::path::Path::new(d).is_dir());
    let mut metin = onay_metni(komut, dizin);
    // Onay gerekiyorsa klasore (ag yolu olabilir) onaydan once bakilmaz.
    let bastan_yok = if onayli { None } else { klasor_yok() };
    let depo = if onayli || bastan_yok.is_some() { Ok(()) } else { crate::depo::denetle(&calisacak, dizin) };
    let (calisacak, onayli) = match depo {
        Ok(()) => (calisacak, onayli),
        Err(neden) => {
            metin.push_str(&format!("\n\nBu klasördeki git deposu kendi programını çalıştırabilir ({neden})."));
            (komut.to_string(), true)
        }
    };
    let siradan = matches!(komut_sinifla(komut, dizin), KomutRisk::OnayGerekli) && olagan_komut(komut, dizin);
    engine.confirm_komut("Terminal komutu çalıştırılsın mı?", &metin, onayli, siradan, cancel)?;
    if let Some(d) = bastan_yok.or_else(klasor_yok) {
        return Err(Error::NotFound(format!("klasör yok: {}", escape(d, 200))));
    }

    let mut cmd = Command::new("powershell.exe");
    cmd.args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command"])
        .arg(format!("[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; {calisacak}"));
    if !onayli {
        // Depo ayari `git status` sirasinda program baslatamasin.
        crate::depo::ortam(&mut cmd);
    }
    if let Some(d) = dizin {
        cmd.current_dir(d);
    }
    let c = yurut(cmd, EN_UZUN, &|| {
        if engine.stopped() {
            Some(Error::Stopped)
        } else {
            cancel.is_cancelled().then(|| Error::Blocked(CANCELLED.into()))
        }
    })?;
    let mut m = format!("çıkış: {}\n", c.kod.unwrap_or(-1));
    if !c.cikti.trim().is_empty() {
        m.push_str(&bas(&c.cikti, EN_COK_CIKTI));
    }
    if !c.hata.trim().is_empty() {
        m.push_str("\nhata:\n");
        m.push_str(&bas(&c.hata, EN_COK_HATA));
    }
    Ok((m, c.kod != Some(0)))
}

/// Ilk `n` karakter; kalan varsa belli edilir ki model ciktiyi tam sanmasin.
fn bas(s: &str, n: usize) -> String {
    match s.char_indices().nth(n) {
        Some((i, _)) => format!("{}\n… [çıktı kesildi]", &s[..i]),
        None => s.into(),
    }
}

struct Cikti {
    kod: Option<i32>,
    cikti: String,
    hata: String,
}

/// Borunun yalniz basini saklar ama sonuna dek okur: dolan boru komutu kilitlemesin.
fn oku(mut r: impl Read + Send + 'static, sinir: usize) -> Receiver<Vec<u8>> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let (mut buf, mut toplam) = ([0u8; 8192], 0usize);
        while let Ok(n) = r.read(&mut buf) {
            if n == 0 {
                break;
            }
            let al = n.min(sinir.saturating_sub(toplam));
            toplam += al;
            if al > 0 && tx.send(buf[..al].to_vec()).is_err() {
                break;
            }
        }
    });
    rx
}

fn topla(rx: &Receiver<Vec<u8>>, bitis: Instant) -> String {
    let mut v = Vec::new();
    loop {
        match rx.recv_timeout(bitis.saturating_duration_since(Instant::now())) {
            Ok(p) => v.extend(p),
            Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => break,
        }
    }
    String::from_utf8_lossy(&v).into_owned()
}

/// `kes` bir hata dondururse ya da sure dolarsa komut ve alt surecleri kapatilir.
fn yurut(mut cmd: Command, sure: Duration, kes: &dyn Fn() -> Option<Error>) -> Result<Cikti> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut c = Surec::baslat(cmd).map_err(|e| Error::Os(format!("PowerShell başlatılamadı: {e}")))?;
    // Bir karakter en cok 4 bayt.
    let cikti = c.child.stdout.take().map(|r| oku(r, EN_COK_CIKTI * 4 + 4));
    let hata = c.child.stderr.take().map(|r| oku(r, EN_COK_HATA * 4 + 4));
    let bas = Instant::now();
    let durum = loop {
        match c.child.try_wait() {
            Ok(Some(d)) => break d,
            Ok(None) => {}
            Err(e) => {
                c.kapat();
                return Err(Error::Os(format!("komut izlenemedi: {e}")));
            }
        }
        if let Some(e) = kes() {
            c.kapat();
            return Err(e);
        }
        if bas.elapsed() >= sure {
            c.kapat();
            return Err(Error::Os(format!("komut {} saniyede bitmedi, kapatıldı", sure.as_secs())));
        }
        std::thread::sleep(YOKLAMA);
    };
    let bitis = Instant::now() + BORU_PAYI;
    let al = |r: Option<Receiver<Vec<u8>>>| r.map_or(String::new(), |r| topla(&r, bitis));
    Ok(Cikti { kod: durum.code(), cikti: al(cikti), hata: al(hata) })
}

struct Surec {
    child: Child,
    #[cfg(windows)]
    is: is_nesnesi::Is,
}
impl Surec {
    fn baslat(mut cmd: Command) -> std::io::Result<Self> {
        #[cfg(windows)]
        {
            let is = is_nesnesi::Is::yeni()?;
            let child = cmd.spawn()?;
            is.ekle(&child);
            Ok(Surec { child, is })
        }
        #[cfg(not(windows))]
        {
            Ok(Surec { child: cmd.spawn()? })
        }
    }

    /// Yalniz durdurma ve sure asiminda: normal bitiste komutun actigi uygulamalar acik kalir.
    fn kapat(&mut self) {
        #[cfg(windows)]
        self.is.kapat();
        #[cfg(unix)]
        let _ = Command::new("kill").args(["-KILL", "--", &format!("-{}", self.child.id())]).status();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(windows)]
mod is_nesnesi {
    use std::ffi::c_void;
    use std::os::windows::io::AsRawHandle;
    #[link(name = "kernel32")]
    extern "system" {
        fn CreateJobObjectW(guvenlik: *const c_void, ad: *const u16) -> *mut c_void;
        fn AssignProcessToJobObject(is: *mut c_void, surec: *mut c_void) -> i32;
        fn TerminateJobObject(is: *mut c_void, kod: u32) -> i32;
        fn CloseHandle(h: *mut c_void) -> i32;
    }
    pub struct Is(*mut c_void);
    impl Is {
        pub fn yeni() -> std::io::Result<Self> {
            let h = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
            if h.is_null() {
                return Err(std::io::Error::last_os_error());
            }
            Ok(Is(h))
        }
        pub fn ekle(&self, c: &std::process::Child) {
            unsafe { AssignProcessToJobObject(self.0, c.as_raw_handle().cast()) };
        }
        pub fn kapat(&self) {
            unsafe { TerminateJobObject(self.0, 1) };
        }
    }
    impl Drop for Is {
        fn drop(&mut self) {
            unsafe { CloseHandle(self.0) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gizli_dosya_dolayli_yoldan_da_onaysiz_okunmaz() {
        for k in ["type a.txt,.env", "type C:.env", "type C:\\Users\\x\\AppData\\Local\\Ajan\\ayarlar.json"] {
            assert!(!onaysiz(k), "{k}");
        }
        let d = |k: &str, d: &str| matches!(komut_sinifla(k, Some(d)), KomutRisk::SaltOkunur(_));
        assert!(!d("type ayarlar.json", "C:\\Users\\x\\AppData\\Local\\Ajan"));
        assert!(!d("type Ajan\\ayarlar.json", "C:\\Users\\x\\AppData\\Local"));
        assert!(!d("git diff ayarlar.json b.txt", "C:\\Users\\x\\AppData\\Local\\Ajan"));
        assert!(!d("type config", "C:\\Users\\x\\.ssh"));
        assert!(d("type not.txt", "C:\\Users\\x\\Documents"));
        assert_eq!(komut_sinifla("type not.txt", None), KomutRisk::SaltOkunur("type not.txt -Encoding UTF8".into()));
    }

    fn onaysiz(k: &str) -> bool {
        matches!(komut_sinifla(k, None), KomutRisk::SaltOkunur(_))
    }

    #[test]
    fn bilinen_sorgular_onaysiz_kalir() {
        for k in [
            "dir", "ls C:\\Users", "Get-ChildItem -Path C:\\Temp -Recurse", "type notlar.txt", "cat C:\\a\\b.txt",
            "Get-Content -Path rapor.md -TotalCount 20", "get-process", "Get-Process -Name chrome", "git status",
            "git status -sb", "git diff --stat", "git log --oneline -5", "git log -n 3", "git diff HEAD~1", "git branch", "git branch -a",
            "where git", "nvidia-smi", "nvidia-smi --query-gpu=name,memory.used --format=csv", "whoami", "whoami /all",
            "pwd", "hostname", "echo merhaba dünya", "python --version", "cargo --version", "ollama list", "ollama ps",
        ] {
            assert!(onaysiz(k), "{k}");
        }
        assert_eq!(
            komut_sinifla("git diff --stat", None),
            KomutRisk::SaltOkunur("git diff --no-ext-diff --no-textconv --stat".into())
        );
    }

    #[test]
    fn gizlenmis_komut_onaysiz_gecmez() {
        for k in [
            "dir\nRemove-Item x", "dir\r\nRemove-Item x", "echo (Remove-Item x)", "echo $(Remove-Item x)", "dir (rm x)",
            "echo @(rm x)", "dir; rm x", "dir | rm", "dir & rm x", "echo x > y", "echo $env:API_KEY", "echo \u{201C}x\u{201D}",
            "dir\u{2028}rm x", "where { rm x }", "git branch -D main", "git branch yeni", "git branch -m a b",
            "git diff --output=x", "git diff --outpu=x", "git diff --ext-diff", "git log --output=x", "git -c a=b status",
            "git push", "nvidia-smi -r", "nvidia-smi -pl 100", "dirty.exe", "lsass", "typeperf x", "hostname yeni",
            "python --version x", "python x.py", "ollama rm qwen", "get-process -ComputerName x", "dir \\\\sunucu\\pay",
            "dir //sunucu/pay", "dir Env:", "type Env:OPENAI_API_KEY", "dir HKLM:\\SAM", "rm x", "Remove-Item x",
        ] {
            assert_eq!(komut_sinifla(k, None), KomutRisk::OnayGerekli, "{k:?}");
        }
    }

    #[test]
    fn olagan_komut_ayrimi() {
        for k in [
            "mkdir yeni", "md D:\\Projeler\\deneme", "Get-Date", "ipconfig", "tasklist", "notepad notlar.txt",
            "explorer D:\\Projeler", "Get-Process | Sort-Object CPU -Descending | Select-Object -First 5", "dir | measure", "Test-Path a.txt",
        ] {
            assert!(olagan_komut(k, None), "{k}");
            assert_eq!(komut_sinifla(k, None), KomutRisk::OnayGerekli, "ayar kapalıyken yine sorulur: {k}");
        }
        for k in [
            "del a.txt", "rm -r x", "Remove-Item x", "rd /s x", "Clear-RecycleBin", "Move-Item a b", "Copy-Item a b", "ren a b",
            "winget install x", "npm install", "pip install x", "reg add HKCU\\x", "sc stop x", "taskkill /im a.exe",
            "Stop-Process -Id 3", "Set-ExecutionPolicy Bypass", "net user a b", "python x.py", "git push", "git reset --hard",
            "git log | sort", "cargo build", "curl a.com", "start x.exe", "explorer x.exe", "explorer a.lnk", "ipconfig /release",
            "mkdir a; rm b", "mkdir a\nrm b", "mkdir $(rm b)", "mkdir a & rm b", "mkdir \\\\sunucu\\a", "dir | rm", "dir | % { rm }",
            "dir | Remove-Item", "dir | sort | Remove-Item", "dir | select > a", "rm x | sort", "type .env | sort",
            "notepad .env", "notepad C:\\Users\\a\\.ssh\\id_rsa", "dir | sort {rm x}", "", "|", "dir |",
        ] {
            assert!(!olagan_komut(k, None), "{k:?}");
        }
        for k in ["explorer powershell", "explorer cmd", "explorer C:\\Windows\\notepad.exe\\", "notepad C:ayarlar.json"] {
            assert!(!olagan_komut(k, None), "{k}");
        }
        // Uzantisiz yolun program olup olmadigina diskte bakilir.
        #[cfg(windows)]
        assert!(!olagan_komut("explorer C:\\Windows\\regedit", None));
        for k in [
            "type C:ayarlar.json",
            "git diff C:\\Users\\x\\AppData\\Local\\\\Ajan\\ayarlar.json NUL",
            "git diff C:\\Users\\x\\AppData\\Local\\.\\Ajan\\ayarlar.json NUL",
        ] {
            assert_eq!(komut_sinifla(k, None), KomutRisk::OnayGerekli, "{k}");
        }
        assert_ne!(komut_sinifla("type C:\\Projeler\\a.txt", None), KomutRisk::OnayGerekli);
        assert!(!olagan_komut("mkdir a", Some("\\\\sunucu\\pay")));
        assert!(!olagan_komut("notepad config", Some("C:\\Users\\a\\.ssh")));
    }

    #[test]
    fn hassas_dosya_onaysiz_okunmaz() {
        for k in [
            "type C:\\Users\\a\\.ssh\\id_rsa", "cat .env", "type a/.env", "type C:\\Users\\a\\SSH~1\\x", "type C:\\Users\\a\\*",
            "type C:\\x\\sunucu.pem", "type not.txt:gizli",
        ] {
            assert_eq!(komut_sinifla(k, None), KomutRisk::OnayGerekli, "{k}");
        }
        assert_eq!(komut_sinifla("type config", Some("C:\\Users\\a\\.ssh")), KomutRisk::OnayGerekli);
        assert_eq!(komut_sinifla("dir", Some("\\\\sunucu\\pay")), KomutRisk::OnayGerekli);
        assert!(!hassas_yol_mu("C:\\belgeler\\sample.txt"));
        for y in ["C:\\u\\.npmrc", "C:/u/.aws/config", "D:\\a\\kasa.kdbx", "C:\\x\\PSReadLine\\ConsoleHost_history.txt", "C:\\f\\logins.json"] {
            assert!(hassas_yol_mu(y), "{y}");
        }
        assert_eq!(komut_sinifla("type a.log -Wait", None), KomutRisk::OnayGerekli);
        assert_eq!(komut_sinifla("where git", None), KomutRisk::SaltOkunur("where.exe git".into()));
        assert!(hassas_yol_mu("C:\\Windows\\System32\\config\\SAM"));
    }

    #[test]
    fn yasak_bosluk_ile_asilmaz() {
        for k in ["", "format  c:", "FORMAT C:", "diskpart", "reg  delete   HKLM\\x"] {
            assert_eq!(komut_sinifla(k, None), KomutRisk::Yasak, "{k:?}");
        }
    }

    #[test]
    fn onay_metni_klasoru_ve_tum_satirlari_gosterir() {
        let m = onay_metni("dir\nrm x\u{202E}y", Some("D:\\gizli"));
        assert!(m.contains("dir\nrm x\\u{202e}y") && m.contains("D:\\gizli"), "{m}");
        assert!(onay_metni("dir", None).contains("Ajan'ın klasörü"));
    }

    #[cfg(windows)]
    fn ps(k: &str) -> Command {
        let mut c = Command::new("powershell.exe");
        c.args(["-NoProfile", "-NonInteractive", "-Command", k]);
        c
    }

    #[cfg(windows)]
    #[test]
    fn sure_asimi_ve_durdurma_komutu_keser() {
        let t = Instant::now();
        assert!(yurut(ps("Start-Sleep 30"), Duration::from_millis(600), &|| None).is_err());
        assert!(matches!(yurut(ps("Start-Sleep 30"), EN_UZUN, &|| Some(Error::Stopped)), Err(Error::Stopped)));
        assert!(t.elapsed() < Duration::from_secs(10), "{:?}", t.elapsed());
    }

    #[test]
    fn kesilen_cikti_belli_olur() {
        assert_eq!(bas("şğı", 3), "şğı");
        assert_eq!(bas("şğıx", 3), "şğı\n… [çıktı kesildi]");
    }

    #[cfg(windows)]
    #[test]
    fn cok_cikti_kilitlemez_ve_kod_doner() {
        let c = yurut(ps("'x' * 300000; [Console]::Error.Write('e' * 100000); exit 3"), EN_UZUN, &|| None).unwrap();
        assert_eq!(c.kod, Some(3));
        assert!(c.cikti.len() > 7000 && c.hata.starts_with('e'));
    }
}
