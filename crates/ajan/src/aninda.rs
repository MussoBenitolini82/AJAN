//! Sifir-LLM (~50 ms) aninda sistem, medya, uygulama ve URL komutlari.
//!
//! Sesli veya yazili kisa sistem komutlarini modele gondermeden yerel olarak
//! siniflandirir ve Windows uzerinde dogrudan calistirir.

use guvenlik::fold;

/// Yerel olarak aninda calistirilabilen komut turleri.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AnindaKomut {
    SesAc,
    SesKis,
    SesSustur,
    MedyaOynatDuraklat,
    MedyaSonraki,
    MedyaOnceki,
    EkraniKilitle,
    MasaustuGoster,
    EkranGoruntusu,
    UygulamaAc(&'static str),
    UrlAc(&'static str, &'static str),
}

/// Kullanici metnini katlayip son noktalama isaretlerini temizleyerek aninda
/// komut olarak siniflandirir. Eslesmezse `None` doner.
pub(crate) fn sinifla(metin: &str) -> Option<AnindaKomut> {
    let katli = fold(metin).replace(['’', '‘'], "'");
    let temiz = katli
        .trim_end_matches(|c: char| matches!(c, '!' | '?' | '.' | ':' | ',' | ';'))
        .trim();

    if temiz.is_empty() {
        return None;
    }

    match temiz {
        // Medya / Ses
        "sesi ac" | "sesi arttir" | "sesi artir" | "sesi yukselt" | "ses ac" => {
            Some(AnindaKomut::SesAc)
        }
        "sesi kis" | "sesi azalt" | "sesi dusur" | "ses kis" => Some(AnindaKomut::SesKis),
        "sesi kapat" | "sustur" | "sessize al" | "sesi kes" => Some(AnindaKomut::SesSustur),
        "muzigi durdur"
        | "sarkiyi durdur"
        | "muzigi duraklat"
        | "muzigi baslat"
        | "sarkiyi baslat"
        | "oynat duraklat" => Some(AnindaKomut::MedyaOynatDuraklat),
        "sonraki sarki" | "sarkiyi gec" | "siradaki sarki" | "sonraki parca" => {
            Some(AnindaKomut::MedyaSonraki)
        }
        "onceki sarki" | "onceki parca" => Some(AnindaKomut::MedyaOnceki),

        // Sistem
        "ekrani kilitle" | "bilgisayari kilitle" | "oturumu kilitle" => {
            Some(AnindaKomut::EkraniKilitle)
        }
        "masaustunu goster" | "masaustune don" => Some(AnindaKomut::MasaustuGoster),
        "ekran goruntusu al" | "ss al" => Some(AnindaKomut::EkranGoruntusu),

        // Uygulamalar
        "whatsapp ac" | "whatsappi ac" | "whatsapp i ac" | "whatsapp'i ac" => {
            Some(AnindaKomut::UygulamaAc("WhatsApp"))
        }
        "chrome ac" | "chromeu ac" | "chrome'u ac" | "google chrome ac" => {
            Some(AnindaKomut::UygulamaAc("Chrome"))
        }
        "opera ac" | "operayi ac" | "opera'yi ac" => Some(AnindaKomut::UygulamaAc("Opera")),
        "edge ac" => Some(AnindaKomut::UygulamaAc("Edge")),
        "spotify ac" | "spotifyi ac" | "spotify'i ac" => Some(AnindaKomut::UygulamaAc("Spotify")),
        "discord ac" | "discordu ac" | "discord'u ac" => Some(AnindaKomut::UygulamaAc("Discord")),
        "steam ac" | "steami ac" | "steam'i ac" => Some(AnindaKomut::UygulamaAc("Steam")),
        "lol ac"
        | "lolu ac"
        | "lol'u ac"
        | "riot ac"
        | "riot games ac"
        | "league of legends ac" => Some(AnindaKomut::UygulamaAc("Riot Client")),
        "not defteri ac" | "not defterini ac" | "notepad ac" => {
            Some(AnindaKomut::UygulamaAc("Not Defteri"))
        }
        "hesap makinesi ac" | "hesap makinesini ac" | "calc ac" => {
            Some(AnindaKomut::UygulamaAc("Hesap Makinesi"))
        }
        "vs code ac" | "visual studio code ac" => Some(AnindaKomut::UygulamaAc("VS Code")),

        // Hizli URL'ler
        "youtube ac" | "youtubeu ac" | "youtube'u ac" | "youtubeyi ac" | "youtube'yi ac" => {
            Some(AnindaKomut::UrlAc("YouTube", "https://www.youtube.com"))
        }
        "gmail ac" => Some(AnindaKomut::UrlAc("Gmail", "https://mail.google.com")),
        "github ac" => Some(AnindaKomut::UrlAc("GitHub", "https://github.com")),

        _ => None,
    }
}

/// Metin bir aninda komutla eslesiyorsa yerel olarak calistirir ve kisa Turkce
/// onay mesaji dondurur. Eslesmezse `None` doner.
pub fn dene_calistir(metin: &str) -> Option<String> {
    let komut = sinifla(metin)?;
    calistir(komut);
    Some(onay_mesaji(komut))
}

fn onay_mesaji(komut: AnindaKomut) -> String {
    match komut {
        AnindaKomut::SesAc => "Ses açıldı.".into(),
        AnindaKomut::SesKis => "Ses kısıldı.".into(),
        AnindaKomut::SesSustur => "Sessize alındı.".into(),
        AnindaKomut::MedyaOynatDuraklat => "Müzik oynat/duraklat uygulandı.".into(),
        AnindaKomut::MedyaSonraki => "Sonraki şarkıya geçildi.".into(),
        AnindaKomut::MedyaOnceki => "Önceki şarkıya geçildi.".into(),
        AnindaKomut::EkraniKilitle => "Ekran kilitlendi.".into(),
        AnindaKomut::MasaustuGoster => "Masaüstü gösteriliyor.".into(),
        AnindaKomut::EkranGoruntusu => "Ekran görüntüsü aracı açıldı.".into(),
        AnindaKomut::UygulamaAc(ad) => format!("{ad} açılıyor…"),
        AnindaKomut::UrlAc(ad, _) => format!("{ad} açılıyor…"),
    }
}

#[cfg(windows)]
fn calistir(komut: AnindaKomut) {
    win::calistir(komut);
}

#[cfg(target_os = "macos")]
fn calistir(komut: AnindaKomut) {
    use std::process::Command;
    match komut {
        AnindaKomut::SesAc => {
            let _ = Command::new("osascript")
                .args(["-e", "set volume output volume ((output volume of (get volume settings)) + 15)"])
                .status();
        }
        AnindaKomut::SesKis => {
            let _ = Command::new("osascript")
                .args(["-e", "set volume output volume ((output volume of (get volume settings)) - 15)"])
                .status();
        }
        AnindaKomut::SesSustur => {
            let _ = Command::new("osascript")
                .args(["-e", "set volume output muted (not (output muted of (get volume settings)))"])
                .status();
        }
        AnindaKomut::EkraniKilitle => {
            let _ = Command::new("pmset").arg("displaysleepnow").status();
        }
        AnindaKomut::UygulamaAc(ad) => {
            let mac_ad = match ad {
                "Not Defteri" => "TextEdit",
                "Hesap Makinesi" => "Calculator",
                "VS Code" => "Visual Studio Code",
                "Chrome" => "Google Chrome",
                "Edge" => "Microsoft Edge",
                diger => diger,
            };
            let _ = Command::new("open").args(["-a", mac_ad]).status();
        }
        AnindaKomut::UrlAc(_, url) => {
            let _ = Command::new("open").arg(url).status();
        }
        AnindaKomut::MedyaOynatDuraklat
        | AnindaKomut::MedyaSonraki
        | AnindaKomut::MedyaOnceki
        | AnindaKomut::MasaustuGoster
        | AnindaKomut::EkranGoruntusu => {}
    }
}

#[cfg(all(not(windows), not(target_os = "macos")))]
fn calistir(_komut: AnindaKomut) {}

#[cfg(windows)]
mod win {
    use super::AnindaKomut;
    use std::os::windows::process::CommandExt;
    use std::path::Path;
    use std::process::Command;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const KEYEVENTF_KEYUP: u32 = 0x0002;

    const VK_LWIN: u8 = 0x5B;
    const VK_LSHIFT: u8 = 0xA0;
    const VK_D: u8 = 0x44;
    const VK_S: u8 = 0x53;

    const VK_VOLUME_MUTE: u8 = 0xAD;
    const VK_VOLUME_DOWN: u8 = 0xAE;
    const VK_VOLUME_UP: u8 = 0xAF;
    const VK_MEDIA_NEXT_TRACK: u8 = 0xB0;
    const VK_MEDIA_PREV_TRACK: u8 = 0xB1;
    const VK_MEDIA_PLAY_PAUSE: u8 = 0xB3;

    #[link(name = "user32")]
    extern "system" {
        fn keybd_event(b_vk: u8, b_scan: u8, dw_flags: u32, dw_extra_info: usize);
        fn LockWorkStation() -> i32;
    }

    fn tus_bas(vk: u8) {
        unsafe {
            keybd_event(vk, 0, 0, 0);
            keybd_event(vk, 0, KEYEVENTF_KEYUP, 0);
        }
    }

    fn kisayol_bas(tuslar: &[u8]) {
        unsafe {
            for &vk in tuslar {
                keybd_event(vk, 0, 0, 0);
            }
            for &vk in tuslar.iter().rev() {
                keybd_event(vk, 0, KEYEVENTF_KEYUP, 0);
            }
        }
    }

    fn cmd_start(hedef: &str) {
        let _ = Command::new("cmd")
            .args(["/C", "start", "", hedef])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }

    fn exe_baslat(program: &str, arglar: &[&str]) {
        let _ = Command::new(program)
            .args(arglar)
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }

    pub(super) fn calistir(komut: AnindaKomut) {
        match komut {
            AnindaKomut::SesAc => {
                for _ in 0..3 {
                    tus_bas(VK_VOLUME_UP);
                }
            }
            AnindaKomut::SesKis => {
                for _ in 0..3 {
                    tus_bas(VK_VOLUME_DOWN);
                }
            }
            AnindaKomut::SesSustur => tus_bas(VK_VOLUME_MUTE),
            AnindaKomut::MedyaOynatDuraklat => tus_bas(VK_MEDIA_PLAY_PAUSE),
            AnindaKomut::MedyaSonraki => tus_bas(VK_MEDIA_NEXT_TRACK),
            AnindaKomut::MedyaOnceki => tus_bas(VK_MEDIA_PREV_TRACK),
            AnindaKomut::EkraniKilitle => unsafe {
                let _ = LockWorkStation();
            },
            AnindaKomut::MasaustuGoster => kisayol_bas(&[VK_LWIN, VK_D]),
            AnindaKomut::EkranGoruntusu => kisayol_bas(&[VK_LWIN, VK_LSHIFT, VK_S]),
            AnindaKomut::UygulamaAc(ad) => uygulama_ac(ad),
            AnindaKomut::UrlAc(_, url) => cmd_start(url),
        }
    }

    fn uygulama_ac(ad: &str) {
        match ad {
            "WhatsApp" => cmd_start("whatsapp:"),
            "Chrome" => cmd_start("chrome"),
            "Opera" => cmd_start("opera"),
            "Edge" => cmd_start("msedge"),
            "Spotify" => cmd_start("spotify:"),
            "Discord" => {
                if let Some(yerel) = std::env::var_os("LOCALAPPDATA") {
                    let guncelleyici = Path::new(&yerel).join("Discord").join("Update.exe");
                    if guncelleyici.exists() {
                        let _ = Command::new(guncelleyici)
                            .args(["--processStart", "Discord.exe"])
                            .creation_flags(CREATE_NO_WINDOW)
                            .spawn();
                        return;
                    }
                }
                cmd_start("discord:");
            }
            "Steam" => cmd_start("steam://open/main"),
            "Riot Client" => {
                const RIOT_EXE: &str = r"C:\Riot Games\Riot Client\RiotClientServices.exe";
                if Path::new(RIOT_EXE).exists() {
                    exe_baslat(RIOT_EXE, &[]);
                } else {
                    cmd_start("Riot Client");
                }
            }
            "Not Defteri" => exe_baslat("notepad.exe", &[]),
            "Hesap Makinesi" => exe_baslat("calc.exe", &[]),
            "VS Code" => cmd_start("code"),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn medya_ve_ses_komutlari() {
        for s in ["sesi aç", "SESİ ARTTIR!", "Sesi artır.", "sesi yükselt?", "Ses aç,"] {
            assert_eq!(sinifla(s), Some(AnindaKomut::SesAc), "input: {s}");
        }
        for s in ["sesi kıs", "Sesi Azalt.", "SESİ DÜŞÜR!", "ses kıs;"] {
            assert_eq!(sinifla(s), Some(AnindaKomut::SesKis), "input: {s}");
        }
        for s in ["sesi kapat", "Sustur!", "sessize al.", "Sesi kes:"] {
            assert_eq!(sinifla(s), Some(AnindaKomut::SesSustur), "input: {s}");
        }
        for s in [
            "müziği durdur",
            "Şarkıyı durdur.",
            "MÜZİĞİ DURAKLAT!",
            "müziği başlat",
            "şarkıyı başlat?",
            "oynat duraklat",
        ] {
            assert_eq!(sinifla(s), Some(AnindaKomut::MedyaOynatDuraklat), "input: {s}");
        }
        for s in ["sonraki şarkı", "Şarkıyı geç!", "sıradaki şarkı.", "Sonraki parça"] {
            assert_eq!(sinifla(s), Some(AnindaKomut::MedyaSonraki), "input: {s}");
        }
        for s in ["önceki şarkı", "Önceki parça!"] {
            assert_eq!(sinifla(s), Some(AnindaKomut::MedyaOnceki), "input: {s}");
        }
    }

    #[test]
    fn sistem_komutlari() {
        for s in ["ekranı kilitle", "Bilgisayarı kilitle.", "OTURUMU KİLİTLE!"] {
            assert_eq!(sinifla(s), Some(AnindaKomut::EkraniKilitle), "input: {s}");
        }
        for s in ["masaüstünü göster", "Masaüstüne dön."] {
            assert_eq!(sinifla(s), Some(AnindaKomut::MasaustuGoster), "input: {s}");
        }
        for s in ["ekran görüntüsü al", "SS al!", "ss al."] {
            assert_eq!(sinifla(s), Some(AnindaKomut::EkranGoruntusu), "input: {s}");
        }
    }

    #[test]
    fn uygulama_ve_url_komutlari() {
        for s in ["whatsapp aç", "WhatsAppı aç.", "whatsapp ı aç!", "WhatsApp'ı aç", "WhatsApp’ı aç."] {
            assert_eq!(sinifla(s), Some(AnindaKomut::UygulamaAc("WhatsApp")), "input: {s}");
        }
        for s in ["chrome aç", "Chromeu aç", "Google Chrome aç!"] {
            assert_eq!(sinifla(s), Some(AnindaKomut::UygulamaAc("Chrome")), "input: {s}");
        }
        for s in ["opera aç", "Operayı aç."] {
            assert_eq!(sinifla(s), Some(AnindaKomut::UygulamaAc("Opera")), "input: {s}");
        }
        assert_eq!(sinifla("Edge aç!"), Some(AnindaKomut::UygulamaAc("Edge")));
        for s in ["spotify aç", "Spotifyı aç."] {
            assert_eq!(sinifla(s), Some(AnindaKomut::UygulamaAc("Spotify")), "input: {s}");
        }
        for s in ["discord aç", "Discordu aç!"] {
            assert_eq!(sinifla(s), Some(AnindaKomut::UygulamaAc("Discord")), "input: {s}");
        }
        for s in ["steam aç", "Steamı aç."] {
            assert_eq!(sinifla(s), Some(AnindaKomut::UygulamaAc("Steam")), "input: {s}");
        }
        for s in ["lol aç", "LoLu aç!", "riot aç", "Riot Games aç.", "League of Legends aç"] {
            assert_eq!(sinifla(s), Some(AnindaKomut::UygulamaAc("Riot Client")), "input: {s}");
        }
        for s in ["not defteri aç", "Not defterini aç.", "Notepad aç!"] {
            assert_eq!(sinifla(s), Some(AnindaKomut::UygulamaAc("Not Defteri")), "input: {s}");
        }
        for s in ["hesap makinesi aç", "Hesap makinesini aç.", "calc aç"] {
            assert_eq!(sinifla(s), Some(AnindaKomut::UygulamaAc("Hesap Makinesi")), "input: {s}");
        }
        for s in ["vs code aç", "Visual Studio Code aç!"] {
            assert_eq!(sinifla(s), Some(AnindaKomut::UygulamaAc("VS Code")), "input: {s}");
        }
        for s in ["youtube aç", "YouTubeu aç", "YouTubeyi aç."] {
            assert_eq!(
                sinifla(s),
                Some(AnindaKomut::UrlAc("YouTube", "https://www.youtube.com")),
                "input: {s}"
            );
        }
        assert_eq!(
            sinifla("Gmail aç."),
            Some(AnindaKomut::UrlAc("Gmail", "https://mail.google.com"))
        );
        assert_eq!(
            sinifla("GitHub aç!"),
            Some(AnindaKomut::UrlAc("GitHub", "https://github.com"))
        );
    }

    #[test]
    fn normal_cumleler_eslesmez() {
        for s in [
            "",
            "   ",
            "...",
            "bugün hava nasıl?",
            "WhatsApp'tan anneme mesaj gönder",
            "YouTube'da kedi videosu ara",
            "Chrome'da yeni sekme aç ve github'a gir",
            "sesi yüzde elliye ayarla",
            "sonraki şarkı ne çalacak",
            "not defterine alışveriş listesi yaz",
            "ekranı kilitlemeden önce kaydet",
        ] {
            assert_eq!(sinifla(s), None, "eslesmemeliydi: {s}");
        }
    }

    #[test]
    fn onay_mesajlari_kisa_ve_turkce() {
        assert_eq!(onay_mesaji(AnindaKomut::SesAc), "Ses açıldı.");
        assert_eq!(onay_mesaji(AnindaKomut::MedyaSonraki), "Sonraki şarkıya geçildi.");
        assert_eq!(onay_mesaji(AnindaKomut::UygulamaAc("WhatsApp")), "WhatsApp açılıyor…");
        assert_eq!(
            onay_mesaji(AnindaKomut::UrlAc("YouTube", "https://www.youtube.com")),
            "YouTube açılıyor…"
        );
    }
}
