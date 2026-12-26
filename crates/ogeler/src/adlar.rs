//! Uygulama adi ve adres cozumu: saf kararlar.
use ortak::{Error, Result, WindowInfo};

/// Buyuk/kucuk harf, Turkce harf, aksan ve noktalama farkini siler.
pub fn sade(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars().flat_map(char::to_lowercase) {
        let c = match c {
            'ı' | 'í' | 'ì' | 'î' | 'ï' => 'i',
            'ş' | 'ś' | 'š' => 's',
            'ğ' => 'g',
            'ü' | 'ú' | 'ù' | 'û' => 'u',
            'ö' | 'ó' | 'ò' | 'ô' | 'õ' => 'o',
            'ç' | 'ć' | 'č' => 'c',
            'â' | 'á' | 'à' | 'ä' | 'ã' | 'å' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'ñ' => 'n',
            '\u{300}'..='\u{36f}' => continue,
            c if c.is_alphanumeric() || c == '+' || c == '#' => c,
            _ => ' ',
        };
        if c != ' ' {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with(' ') {
            out.push(' ');
        }
    }
    out.truncate(out.trim_end().len());
    out
}

/// Modelin yazdigi ad yalniz bir addir: yol, adres, degisken ya da komut satiri olamaz.
pub fn ad_denetle(ad: &str) -> Result<String> {
    let yasak = |c: char| c.is_control() || "\\/:*?\"<>|%^&;$`=@".contains(c);
    if ad.contains(yasak) || ad.contains("..") {
        return Err(Error::Blocked("yalniz uygulama adi verilebilir; yol, adres veya komut degil".into()));
    }
    let ad = ad.trim();
    if ad.chars().count() > 80 {
        return Err(Error::NotFound("uygulama adi cok uzun".into()));
    }
    let govde = match ad.get(ad.len().saturating_sub(4)..) {
        Some(son) if son.eq_ignore_ascii_case(".exe") => &ad[..ad.len() - 4],
        _ => ad,
    };
    let mut s = sade(govde);
    for ek in [" uygulamasini", " uygulamasi", " programi", " app", " application"] {
        if let Some(k) = s.strip_suffix(ek) {
            s = k.to_owned();
        }
    }
    if s.is_empty() {
        return Err(Error::NotFound("uygulama adi bos".into()));
    }
    Ok(s)
}

#[derive(Debug, PartialEq, Eq)]
pub enum Yer {
    /// System32 altindaki sabit dosya.
    Sistem(&'static str),
    /// Windows klasorundeki sabit dosya.
    Windows(&'static str),
    /// Koddaki sabit adres.
    Adres(&'static str),
    Tarayici,
    /// App Paths'te bu dosya, yoksa Baslat'ta bu adlardan biri.
    Baslat(&'static str, &'static [&'static str]),
}

type Bilinen = (Yer, &'static [&'static str]);

/// Herkesin kullandigi adlar ve acilinca beklenen exe'ler; `ad` sadelestirilmis olmali.
pub fn bilinen(ad: &str) -> Option<Bilinen> {
    use Yer::*;
    let b: Bilinen = match ad {
        "not defteri" | "notdefteri" | "notepad" => (Sistem("notepad.exe"), &["notepad.exe"]),
        "hesap makinesi" | "hesapmakinesi" | "calculator" | "calc" => {
            (Sistem("calc.exe"), &["calculatorapp.exe", "calculator.exe", "win32calc.exe"])
        }
        "dosya gezgini" | "windows gezgini" | "gezgin" | "dosyalar" | "file explorer" | "explorer" => {
            (Windows("explorer.exe"), &["explorer.exe"])
        }
        "tarayici" | "internet tarayicisi" | "web tarayicisi" | "varsayilan tarayici" | "browser" | "web browser"
        | "default browser" | "internet" => (Tarayici, &[]),
        "ayarlar" | "windows ayarlari" | "settings" => (Adres("ms-settings:"), &["systemsettings.exe"]),
        "gorev yoneticisi" | "task manager" | "taskmgr" => (Sistem("taskmgr.exe"), &["taskmgr.exe"]),
        "denetim masasi" | "control panel" => (Sistem("control.exe"), &["explorer.exe"]),
        "komut istemi" | "command prompt" | "cmd" => (Sistem("cmd.exe"), &["cmd.exe", "windowsterminal.exe"]),
        "paint" | "mspaint" => (Baslat("mspaint.exe", &["paint"]), &["mspaint.exe"]),
        "terminal" | "windows terminal" | "wt" => {
            (Baslat("wt.exe", &["terminal", "windows terminal"]), &["windowsterminal.exe"])
        }
        "ekran alintisi araci" | "ekran alintisi" | "snipping tool" => {
            (Baslat("", &["ekran alintisi araci", "snipping tool"]), &["snippingtool.exe"])
        }
        "kamera" | "camera" => (Baslat("", &["kamera", "camera"]), &[]),
        "fotograflar" | "photos" => (
            Baslat("", &["fotograflar", "photos", "microsoft fotograflar", "microsoft photos"]),
            &["photos.exe", "microsoft.photos.exe"],
        ),
        "takvim" | "calendar" => (Baslat("", &["takvim", "calendar"]), &[]),
        "saat" | "clock" => (Baslat("", &["saat", "clock"]), &[]),
        "hava durumu" | "weather" => (Baslat("", &["hava durumu", "weather"]), &[]),
        "magaza" | "store" | "microsoft store" => (Baslat("", &["microsoft store"]), &["winstore.app.exe"]),
        "word" => (Baslat("winword.exe", &["word"]), &["winword.exe"]),
        "excel" => (Baslat("excel.exe", &["excel"]), &["excel.exe"]),
        "powerpoint" => (Baslat("powerpnt.exe", &["powerpoint"]), &["powerpnt.exe"]),
        "chrome" | "google chrome" => (Baslat("chrome.exe", &["google chrome"]), &["chrome.exe"]),
        "edge" | "microsoft edge" => (Baslat("msedge.exe", &["microsoft edge"]), &["msedge.exe"]),
        _ => return None,
    };
    Some(b)
}

/// App Paths anahtar adi; guvenli degilse None.
pub fn app_paths_adi(ad: &str) -> Option<String> {
    let ok = !ad.is_empty() && ad.chars().all(|c| c.is_ascii_alphanumeric() || " +-_.".contains(c));
    ok.then(|| format!("{ad}.exe"))
}

#[derive(Debug, PartialEq, Eq)]
pub enum Eslesme {
    Tek(usize),
    /// Belirsiz: adaylari soyle.
    Cok(Vec<String>),
    Yok,
}

/// Baslat kayitlari icinde ad arar: once tam, sonra kelimelerin hepsi. Birden cok farkli ad: belirsiz.
pub fn esle(aranan: &str, adlar: &[String]) -> Eslesme {
    let sadeler: Vec<String> = adlar.iter().map(|a| sade(a)).collect();
    if let Some(i) = sadeler.iter().position(|s| !s.is_empty() && s == aranan) {
        return Eslesme::Tek(i);
    }
    let kelimeler: Vec<&str> = aranan.split(' ').filter(|k| !k.is_empty()).collect();
    // Tek harf ("d'yi aç") yalniz tam adla eslesir; yoksa d ile baslayan tek program acilirdi.
    if kelimeler.is_empty() || aranan.chars().count() < 2 {
        return Eslesme::Yok;
    }
    let mut v: Vec<usize> = Vec::new();
    for (i, s) in sadeler.iter().enumerate() {
        let kaldirici = ["uninstall", "kaldir", "unins"].iter().any(|k| s.contains(k));
        let uyar = kelimeler.iter().all(|k| s.split(' ').any(|w| w.starts_with(k)));
        if uyar && !kaldirici && !v.iter().any(|&j| sadeler[j] == *s) {
            v.push(i);
        }
    }
    match v[..] {
        [] => Eslesme::Yok,
        [i] => Eslesme::Tek(i),
        _ => Eslesme::Cok(v.iter().take(8).map(|&i| adlar[i].clone()).collect()),
    }
}

/// Yalniz http/https, sunuculu, kimlik bilgisiz adres.
pub fn adres_denetle(adres: &str) -> Result<String> {
    let engel = |s: &str| Err(Error::Blocked(s.to_owned()));
    let adres = adres.trim_matches(' ');
    if adres.len() > 2000 {
        return engel("adres cok uzun");
    }
    if adres.chars().any(|c| c.is_control() || c.is_whitespace() || c == '\\') {
        return engel("adreste bosluk veya gecersiz karakter var");
    }
    // Ayristirici "https:a" gibi bicimleri duzeltir; bunlari kabul etme.
    let Some((sema, kalan)) = adres.split_once("://") else {
        return engel("adres http:// veya https:// ile baslamali");
    };
    if !sema.eq_ignore_ascii_case("http") && !sema.eq_ignore_ascii_case("https") {
        return engel("yalniz http ve https adresleri acilir");
    }
    let yetki = kalan.split(['/', '?', '#']).next().unwrap_or("");
    if yetki.is_empty() {
        return engel("adreste sunucu yok");
    }
    if yetki.contains('@') {
        return engel("adreste kullanici adi veya parola olamaz");
    }
    match url::Url::parse(adres) {
        Ok(u) if u.username().is_empty() && u.password().is_none() && u.has_host() => Ok(u.into()),
        _ => engel("adres gecersiz"),
    }
}

/// Acma sonrasi one getirilecek pencere. `bekledi`: yeni pencere icin taninan sure doldu.
pub fn acilan_pencere<'a>(
    once: &[WindowInfo],
    simdi: &'a [WindowInfo],
    beklenen: &[String],
    ad: &str,
    bekledi: bool,
) -> Option<&'a WindowInfo> {
    let yeni = |w: &WindowInfo| !once.iter().any(|o| o.hwnd == w.hwnd && o.pid == w.pid);
    let exe = |w: &WindowInfo| beklenen.contains(&w.exe);
    let adi = |w: &WindowInfo| {
        let govde = w.exe.trim_end_matches(".exe");
        !ad.is_empty() && beklenen.is_empty() && (sade(&w.title).contains(ad) || sade(govde) == ad.replace(' ', ""))
    };
    let baslik_degisti = |w: &WindowInfo| once.iter().any(|o| o.hwnd == w.hwnd && o.title != w.title);
    let bul = |f: &dyn Fn(&WindowInfo) -> bool| simdi.iter().find(|w| f(w));
    bul(&|w| yeni(w) && (exe(w) || adi(w))).or_else(|| bul(&|w| exe(w) && baslik_degisti(w))).or_else(|| {
        if bekledi {
            // Kim oldugu bilinmeyen pencere ancak tek yeni pencereyse kabul edilir.
            let tek = beklenen.is_empty() && simdi.iter().filter(|w| yeni(w)).count() == 1;
            bul(&|w| exe(w) || adi(w)).or_else(|| bul(&|w| tek && yeni(w)))
        } else {
            None
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ortak::Rect;

    #[test]
    fn sadelestirme() {
        assert_eq!(sade("  İŞLEM  Çizelgesi-IĞDIR "), "islem cizelgesi igdir");
        assert_eq!(sade("Notepad++"), "notepad++");
        assert_eq!(sade("Hesap Makinesi"), sade("HESAP MAKİNESİ"));
        assert_eq!(sade("Cafe\u{301}"), "cafe");
    }

    #[test]
    fn ad_kabul_ve_ret() {
        assert_eq!(ad_denetle("Not Defteri uygulaması").unwrap(), "not defteri");
        assert_eq!(ad_denetle("NOTEPAD.EXE").unwrap(), "notepad");
        assert_eq!(ad_denetle("ğ").unwrap(), "g");
        assert_eq!(ad_denetle("Baldur's Gate 3").unwrap(), sade("Baldur's Gate 3"));
        for k in [
            "C:\\a.exe",
            "..\\x",
            "a/b",
            "cmd & calc",
            "ms-settings:x",
            "%TEMP%",
            "\"a\"",
            "a;b",
            "a|b",
            "$(x)",
            "a\nb",
            "\\\\s\\p",
            "shell:startup",
            "https://x.com",
        ] {
            assert!(matches!(ad_denetle(k), Err(Error::Blocked(_))), "{k}");
        }
        assert!(ad_denetle("  ").is_err() && ad_denetle(&"a".repeat(81)).is_err());
        // Argumanli ad bilinen bir ada donusmez.
        assert!(bilinen(&ad_denetle("notepad gizli.txt").unwrap()).is_none());
    }

    #[test]
    fn bilinen_adlar() {
        let y = |s: &str| bilinen(&ad_denetle(s).unwrap()).map(|b| b.0);
        assert_eq!(y("Hesap Makinesi"), Some(Yer::Sistem("calc.exe")));
        assert_eq!(y("Not Defteri"), y("notepad"));
        assert_eq!(y("TARAYICI"), Some(Yer::Tarayici));
        assert_eq!(y("tarayıcı"), Some(Yer::Tarayici));
        assert_eq!(y("Dosya Gezgini"), Some(Yer::Windows("explorer.exe")));
        assert_eq!(y("Ayarlar"), y("settings"));
        assert!(y("paint").is_some() && y("terminal").is_some() && y("bilinmeyen").is_none());
    }

    #[test]
    fn baslat_eslesmesi() {
        let v: Vec<String> = [
            "Visual Studio 2022",
            "Visual Studio Code",
            "Spotify",
            "Spotify",
            "Uninstall Foo",
            "Müzik Çalar",
            "Foo Bar",
        ]
        .map(String::from)
        .into();
        assert_eq!(esle("spotify", &v), Eslesme::Tek(2));
        assert_eq!(esle("muzik", &v), Eslesme::Tek(5));
        assert_eq!(esle("foo", &v), Eslesme::Tek(6));
        assert_eq!(esle("studio code", &v), Eslesme::Tek(1));
        assert_eq!(esle("visual studio", &v), Eslesme::Cok(vec![v[0].clone(), v[1].clone()]));
        assert_eq!(esle("yok", &v), Eslesme::Yok);
        assert_eq!(esle("", &v), Eslesme::Yok);
        for tek in ["s", "m", "f", "2"] {
            assert_eq!(esle(tek, &v), Eslesme::Yok, "{tek}");
        }
        assert_eq!(esle("x", &["X".to_string(), "Xbox".into()]), Eslesme::Tek(0));
    }

    #[test]
    fn app_paths() {
        assert_eq!(app_paths_adi("7zfm").as_deref(), Some("7zfm.exe"));
        assert!(app_paths_adi("a\\b").is_none() && app_paths_adi("").is_none());
    }

    #[test]
    fn adresler() {
        assert_eq!(adres_denetle(" https://Example.com/a?b=c#d ").unwrap(), "https://example.com/a?b=c#d");
        assert_eq!(adres_denetle("http://localhost:3000").unwrap(), "http://localhost:3000/");
        assert_eq!(adres_denetle("https://x.com/\"a\"").unwrap(), "https://x.com/%22a%22");
        for k in [
            "",
            "example.com",
            "file:///c:/a",
            "javascript:alert(1)",
            "ms-settings:",
            "https:example.com",
            "https://",
            "https://u:p@x.com",
            "https://u@x.com",
            "https://@x.com",
            "https://x.com/a b",
            "https://x.com/\na",
            "https:\\\\x.com",
            "ftp://x.com",
            "data:text/html,x",
            "https:///x.com",
        ] {
            assert!(matches!(adres_denetle(k), Err(Error::Blocked(_))), "{k}");
        }
    }

    fn w(hwnd: isize, exe: &str, title: &str) -> WindowInfo {
        WindowInfo {
            hwnd,
            pid: 1,
            start_time: 1,
            exe: exe.into(),
            title: title.into(),
            rect: Rect::default(),
            foreground: false,
            elevated: false,
        }
    }

    #[test]
    fn acilan_pencere_secimi() {
        let once = [w(1, "ide.exe", "ide"), w(2, "chrome.exe", "a"), w(3, "chrome.exe", "b")];
        let b = ["chrome.exe".to_string()];
        let sec = |simdi: &[WindowInfo], b: &[String], ad: &str, g| {
            acilan_pencere(&once, simdi, b, ad, g).map(|w| w.hwnd)
        };
        // Yeni pencere yok, sekme var olan pencerede acildi: basligi degisen.
        let sekme = [w(1, "ide.exe", "ide"), w(2, "chrome.exe", "a"), w(3, "chrome.exe", "yeni")];
        assert_eq!(sec(&sekme, &b, "", false), Some(3));
        // Hicbir iz yok: sure dolana dek bekle, sonra en ondeki.
        assert_eq!(sec(&once, &b, "", false), None);
        assert_eq!(sec(&once, &b, "", true), Some(2));
        // Yeni pencere her seyden once gelir; baska uygulamanin penceresi gelmez.
        let yeni = [w(8, "baska.exe", "x"), w(9, "chrome.exe", "y"), w(3, "chrome.exe", "yeni")];
        assert_eq!(sec(&yeni, &b, "", false), Some(9));
        // Exe bilinmiyorsa ada gore.
        assert_eq!(sec(&[w(7, "x.exe", "t"), w(9, "spotify.exe", "t")], &[], "spotify", false), Some(9));
        assert_eq!(sec(&[w(7, "x.exe", "t")], &[], "spotify", false), None);
        assert_eq!(sec(&[w(7, "x.exe", "t")], &[], "spotify", true), Some(7));
        assert_eq!(sec(&[w(7, "x.exe", "t"), w(8, "y.exe", "t")], &[], "spotify", true), None);
        assert_eq!(sec(&[w(7, "x.exe", "t")], &b, "", true), None);
    }
}
