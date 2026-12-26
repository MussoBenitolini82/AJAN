//! EMA Lightning: bilgisayarda calisan, yalniz Turkce bilen sinir agi sesi.
//! Python sureci bir kez yuklenir, konusmaci birakilinca kapanir (bkz. ema.py).
use std::io::{Read, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

const BETIK: &str = include_str!("ema.py");
/// Betik komut satirina (32 bin harf) sigmayabilir: once stdin'den okunur, istekler ardindan gelir.
const ACILIS: &str = "import sys;exec(compile(sys.stdin.buffer.read(int(sys.argv[2])),'ema.py','exec'))";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// Yuklenmesi (ilk acilista disk soguk) ve sonraki ses parcasi icin ust sinirlar.
const YUKLEME: Duration = Duration::from_secs(30);
const CUMLE: Duration = Duration::from_secs(10);
/// Parcalar en cok 4 sn'dir (48 kHz'te 384 KB); cok ustu bozuk veridir.
const EN_COK_BAYT: usize = 4_000_000;
const HATA: u32 = u32::MAX;
/// EMA'nin sesi: 48 kHz s16 tek kanal.
pub const HIZ: u32 = 48_000;
pub const BAYT_SN: u32 = HIZ * 2;

/// `modeller/ema`: model dosyalari ve kendi Python ortami.
pub fn bul() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok();
    let k = exe.as_deref().and_then(Path::parent);
    let adaylar = [
        std::env::var_os("AJAN_EMA").map(PathBuf::from),
        k.map(|k| k.join("modeller").join("ema")),
        k.and_then(Path::parent).map(|k| k.join("modeller").join("ema")),
    ];
    adaylar.into_iter().flatten().find(|p| python(p).is_file() && p.join("ema.pt").is_file() && p.join("decoder.pt").is_file())
}

fn python(kok: &Path) -> PathBuf {
    // Kurulum dosyasindaki Python tasinabilirdir: `Scripts` klasoru yoktur.
    let tasinir = kok.join("ortam").join("python.exe");
    if tasinir.is_file() { tasinir } else { kok.join("ortam").join("Scripts").join("python.exe") }
}

#[derive(Debug, PartialEq)]
pub enum Durum {
    Bekle,
    /// Son istegin sesinden bir parca (48 kHz s16 tek kanal).
    Parca(Vec<u8>),
    /// Son istegin sesi tamamlandi; false: metin okunamadi, surec saglam.
    Bitti(bool),
    /// Surec coktu ya da takildi; bir daha kullanilmaz.
    Olu,
}

pub struct Ema {
    cocuk: Option<Child>,
    /// Yazici is parcacigina: girdisini okumayan surec konusmaciyi kilitlemesin.
    gir: mpsc::Sender<Vec<u8>>,
    al: Receiver<(u32, Durum)>,
    yuklendi: bool,
    /// Son yollanan satirin sirasi; eski siralarin sesi atilir.
    no: u32,
    /// Bitisi gelmemis satir sayisi.
    acik: u32,
    /// Surecin en son saglam goruldugu an.
    canli: Instant,
}

impl Ema {
    /// `uyandir`, surecten her haber geldiginde cagrilir.
    pub fn baslat(kok: &Path, uyandir: impl Fn() + Send + 'static) -> Option<Self> {
        Self::surec(Command::new(python(kok)).args(["-I", "-X", "utf8", "-c", ACILIS]).arg(kok).arg(BETIK.len().to_string()), BETIK.as_bytes(), uyandir)
    }

    fn surec(komut: &mut Command, once: &[u8], uyandir: impl Fn() + Send + 'static) -> Option<Self> {
        let mut cocuk = komut.creation_flags(CREATE_NO_WINDOW).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
        let (gir, cik) = (cocuk.stdin.take()?, cocuk.stdout.take()?);
        let Some(mut e) = Self::bagla(gir, cik, uyandir) else {
            let _ = cocuk.kill();
            let _ = cocuk.wait();
            return None;
        };
        e.cocuk = Some(cocuk);
        e.gir.send(once.to_vec()).ok()?;
        Some(e)
    }

    pub(crate) fn bagla(mut gir: impl Write + Send + 'static, cik: impl Read + Send + 'static, uyandir: impl Fn() + Send + 'static) -> Option<Self> {
        let (ver, al) = mpsc::channel();
        std::thread::Builder::new()
            .name("ses-ema".into())
            .spawn(move || {
                oku(cik, |h| {
                    let alindi = ver.send(h).is_ok();
                    uyandir();
                    alindi
                });
                drop(ver);
                uyandir();
            })
            .ok()?;
        let (yaz, yazilacak) = mpsc::channel::<Vec<u8>>();
        std::thread::Builder::new()
            .name("ses-ema-yaz".into())
            .spawn(move || {
                // Surec kapatilinca bekleyen yazma hata verir ve biter.
                for b in yazilacak {
                    if gir.write_all(&b).and_then(|()| gir.flush()).is_err() {
                        return;
                    }
                }
            })
            .ok()?;
        Some(Self { cocuk: None, gir: yaz, al, yuklendi: false, no: 0, acik: 0, canli: Instant::now() })
    }

    /// Model yuklendi mi (son `durum` cagrisina gore).
    pub fn hazir(&self) -> bool {
        self.yuklendi
    }

    fn yolla(&mut self, metin: &str) -> bool {
        // Onceki is bitmediyse saati surer: araya giren sozler takilmayi gizlemesin.
        if self.yuklendi && self.acik == 0 {
            self.canli = Instant::now();
        }
        self.no = self.no.wrapping_add(1);
        self.acik += 1;
        let satir = format!("{} {}\n", self.no, metin.split_whitespace().collect::<Vec<_>>().join(" "));
        self.gir.send(satir.into_bytes()).is_ok()
    }

    /// Metni okutmaya baslar; sesi `durum` parca parca verir. Suren uretim kesilir.
    pub fn iste(&mut self, metin: &str) -> bool {
        self.yolla(metin)
    }

    /// Suren istegin sesi artik istenmiyor.
    pub fn vazgec(&mut self) -> bool {
        self.yolla("")
    }

    pub fn durum(&mut self) -> Durum {
        loop {
            match self.al.try_recv() {
                Ok((no, d)) => {
                    self.canli = Instant::now();
                    if !self.yuklendi {
                        self.yuklendi = true;
                        continue;
                    }
                    if matches!(d, Durum::Bitti(_)) {
                        self.acik = self.acik.saturating_sub(1);
                    }
                    if no == self.no {
                        return d;
                    }
                }
                Err(TryRecvError::Disconnected) => return Durum::Olu,
                Err(TryRecvError::Empty) => {
                    let sinir = if self.yuklendi { CUMLE } else { YUKLEME };
                    let bekleniyor = self.acik > 0 || !self.yuklendi;
                    return if bekleniyor && self.canli.elapsed() > sinir { Durum::Olu } else { Durum::Bekle };
                }
            }
        }
    }
}

impl Drop for Ema {
    fn drop(&mut self) {
        if let Some(c) = self.cocuk.as_mut() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

/// Surecin cikisini okur (bicimi: ema.py); `ver` false derse ya da akis bozulursa biter.
fn oku(mut cik: impl Read, ver: impl Fn((u32, Durum)) -> bool) {
    let mut b = [0u8; 4];
    let mut sayi = |cik: &mut dyn Read| cik.read_exact(&mut b).is_ok().then(|| u32::from_le_bytes(b));
    if sayi(&mut cik) != Some(u32::from_le_bytes(*b"EMA2")) || !ver((0, Durum::Bekle)) {
        return;
    }
    while let (Some(no), Some(n)) = (sayi(&mut cik), sayi(&mut cik)) {
        let d = match n {
            0 => Durum::Bitti(true),
            HATA => Durum::Bitti(false),
            n if n as usize > EN_COK_BAYT || n % 2 != 0 => return,
            n => {
                let mut v = vec![0; n as usize];
                if cik.read_exact(&mut v).is_err() {
                    return;
                }
                Durum::Parca(v)
            }
        };
        if !ver((no, d)) {
            return;
        }
    }
}

/// Uzun metin cumle cumle okutulur: ilk ses erken gelir. Kisa cumleler bir arada kalir.
pub fn cumleler(m: &str) -> Vec<String> {
    const EN_AZ: usize = 40;
    let (mut v, mut bas) = (Vec::new(), 0);
    for (i, c) in m.char_indices() {
        let son = i + c.len_utf8();
        let biter = matches!(c, '.' | '!' | '?' | '…')
            && m[son..].starts_with(char::is_whitespace)
            && !(c == '.' && m[..i].ends_with(|x: char| x.is_ascii_digit()));
        if biter && m[bas..son].chars().count() >= EN_AZ {
            v.push(m[bas..son].trim().to_string());
            bas = son;
        }
    }
    v.push(m[bas..].trim().to_string());
    v.retain(|s| !s.is_empty());
    v
}

#[cfg(test)]
pub(crate) mod testler {
    use super::*;

    #[test]
    fn uzun_metin_cumlelere_bolunur() {
        assert_eq!(cumleler("Açtım. Başka?"), ["Açtım. Başka?"]);
        let v = cumleler("Yarın hava yağmurlu görünüyor, şemsiyeni almayı unutma. Sınav 3. katta, saat 15.00'te. Kolay gelsin!");
        assert_eq!(v, ["Yarın hava yağmurlu görünüyor, şemsiyeni almayı unutma.", "Sınav 3. katta, saat 15.00'te. Kolay gelsin!"]);
        assert!(cumleler("  ").is_empty());
    }

    /// Betigin `e` olarak yazdigi satirlarla konusan sahte surec.
    pub(crate) fn sahte(yanit: impl Fn(u32, &str, &mut dyn Write) + Send + 'static, uyandir: impl Fn() + Send + 'static) -> Ema {
        let ((gir_oku, gir), (cik, mut cik_yaz)) = (std::io::pipe().unwrap(), std::io::pipe().unwrap());
        std::thread::spawn(move || {
            cik_yaz.write_all(b"EMA2").unwrap();
            for l in std::io::BufRead::lines(std::io::BufReader::new(gir_oku)).map_while(Result::ok) {
                let (no, m) = l.split_once(' ').unwrap();
                yanit(no.parse().unwrap(), m, &mut cik_yaz);
            }
        });
        Ema::bagla(gir, cik, uyandir).unwrap()
    }

    pub(crate) fn parca(no: u32, v: &[u8]) -> Vec<u8> {
        [&no.to_le_bytes()[..], &(v.len() as u32).to_le_bytes(), v].concat()
    }

    fn bekle(e: &mut Ema) -> Durum {
        let b = Instant::now();
        loop {
            match e.durum() {
                Durum::Bekle if b.elapsed() < Duration::from_secs(40) => std::thread::sleep(Duration::from_millis(2)),
                d => return d,
            }
        }
    }

    /// Bitene kadar gelen parcalar.
    fn topla(e: &mut Ema) -> Vec<Vec<u8>> {
        let mut v = Vec::new();
        loop {
            match bekle(e) {
                Durum::Parca(p) => v.push(p),
                Durum::Bitti(true) => return v,
                d => panic!("{d:?}"),
            }
        }
    }

    #[test]
    fn parcalar_sirayla_gelir_ve_eski_istegin_sesi_atilir() {
        let mut e = sahte(|no, m, cik| {
            let mut v = Vec::new();
            for k in m.as_bytes().chunks(2).filter(|_| m != "bozuk") {
                v.extend(parca(no, k));
            }
            v.extend(if m == "bozuk" { [no.to_le_bytes(), HATA.to_le_bytes()].concat() } else { parca(no, b"") });
            cik.write_all(&v).unwrap();
        }, || ());
        assert!(e.iste(" abcd\n e "));
        assert_eq!(topla(&mut e), [b"ab", b"cd", b" e"]);
        assert!(e.iste("eski") && e.vazgec() && e.iste("daha eski!") && e.iste("yeni"));
        assert_eq!(topla(&mut e), [b"ye", b"ni"]);
        assert!(e.iste("bozuk"));
        assert_eq!(bekle(&mut e), Durum::Bitti(false));
        assert!(e.iste("iyi!"));
        assert_eq!(topla(&mut e), [b"iy", b"i!"]);
        assert_eq!((e.durum(), e.acik), (Durum::Bekle, 0));
    }

    #[test]
    fn bozuk_akis_sureci_bitirir() {
        for v in [parca(1, b"tek"), [1u32.to_le_bytes(), 0x7fff_fffeu32.to_le_bytes()].concat()] {
            let mut e = sahte(move |_, _, cik| cik.write_all(&v).unwrap(), || ());
            assert!(e.iste("söz"));
            assert_eq!(bekle(&mut e), Durum::Olu);
        }
    }

    /// Yanit vermeyen surec, araya giren sozlerle saati sifirlanmadan "olu" sayilir; bosta bekleyen sayilmaz.
    #[test]
    fn takilan_surec_bulunur() {
        let mut e = sahte(|_, _, _| (), || ());
        while !e.yuklendi {
            e.durum();
            std::thread::yield_now();
        }
        let once = Instant::now().checked_sub(CUMLE + Duration::from_secs(1)).unwrap();
        e.canli = once;
        assert_eq!(e.durum(), Durum::Bekle);
        assert!(e.iste("bir"));
        assert_eq!(e.durum(), Durum::Bekle);
        e.canli = once;
        assert!(e.vazgec() && e.iste("iki"));
        assert_eq!(e.durum(), Durum::Olu);
    }

    /// Girdisini hic okumayan surec: boru dolsa da ne acilis ne istek bekletir, birakilinca kapanir.
    #[test]
    fn girdisini_okumayan_surec_kilitlemez() {
        let (bitti, bekle) = mpsc::channel();
        std::thread::spawn(move || {
            let mut e = Ema::surec(Command::new("ping").args(["-n", "30", "127.0.0.1"]), &[b' '; 200_000], || ()).unwrap();
            assert!(e.iste(&"uzun söz ".repeat(20_000)) && e.vazgec());
            drop(e);
            bitti.send(()).unwrap();
        });
        assert!(bekle.recv_timeout(Duration::from_secs(10)).is_ok());
    }

    /// Kapanan surec takilma degil, hemen "olu" sayilir: konusmaci yedek sese doner.
    #[test]
    fn olen_surec_bildirilir() {
        let mut e = Ema::surec(Command::new("cmd").args(["/c", "echo bozuk"]), b"", || ()).unwrap();
        e.iste("Merhaba");
        assert_eq!(bekle(&mut e), Durum::Olu);
    }

    /// AJAN_EMA kurulu klasoru gostermeli. Ses cikarmaz.
    #[test]
    #[ignore = "EMA kurulumu ister"]
    fn canli_uretim() {
        let b = Instant::now();
        let mut e = Ema::baslat(&bul().expect("AJAN_EMA"), || ()).unwrap();
        for (i, m) in ["Merhaba, ben Ajan.", "YouTube'da Taylor Swift'in son klibini açtım.", "Yarın hava yağmurlu görünüyor, şemsiyeni unutma."].iter().enumerate() {
            let t = Instant::now();
            assert!(e.iste(m));
            let d = bekle(&mut e);
            let Durum::Parca(p) = d else { panic!("{m}: {d:?}") };
            let ilk = t.elapsed().as_millis();
            let n = p.len() + topla(&mut e).concat().len();
            println!("{i}: ilk ses {ilk} ms, tümü {} ms (baştan {} ms), {:.1} sn ses", t.elapsed().as_millis(), b.elapsed().as_millis(), n as f32 / BAYT_SN as f32);
        }
        // Vazgecilen uzun istek sonrakini bekletmez, sesi ona karismaz.
        let uzun = "Bu cümle uzun uzun okunacaktı ama kullanıcı araya girdi ve vazgeçildi. ".repeat(12);
        assert!(e.iste(&uzun));
        assert!(matches!(bekle(&mut e), Durum::Parca(_)));
        let t = Instant::now();
        assert!(e.vazgec());
        assert!(e.iste("Tamam."));
        let n = topla(&mut e).concat().len();
        println!("vazgeçme sonrası: {} ms", t.elapsed().as_millis());
        assert!(n < 200_000, "{n}");
        assert!(t.elapsed() < Duration::from_secs(1));
        assert_eq!(e.durum(), Durum::Bekle);
        // Okunacak harfi olmayan metin: ses yok ama surec saglam.
        assert!(e.iste("..."));
        println!("harfsiz: {:?}", bekle(&mut e));
        assert!(e.iste("Oldu."));
        assert!(!topla(&mut e).is_empty());
    }
}
