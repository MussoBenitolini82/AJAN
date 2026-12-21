//! Tus birlesimi cozumleme (saf; klavye duzeni disaridan verilir).
//! Tus adlari Freefall `keys.rs` ve DeskDive `win32/input.rs` temel alinarak yazildi (MIT).
use ortak::{Error, Result};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Combo {
    /// Basma sirasiyla sanal tuslar; degistiriciler once.
    Keys(Vec<u16>),
    /// Degistiricisiz isaret: duzenden bagimsiz Unicode olarak yazilir (AltGr/olu tus derdi yok).
    Char(char),
}

const CTRL: u16 = VK_LCONTROL.0;
const SHIFT: u16 = VK_LSHIFT.0;
const ALT: u16 = VK_LMENU.0;
const WIN: u16 = VK_LWIN.0;
/// Basma sirasi. Win+Shift+S gibi birlesimlerde sira onemli degil.
const ORDER: [u16; 4] = [WIN, CTRL, ALT, SHIFT];

fn modifier(name: &str) -> Option<u16> {
    Some(match name {
        "ctrl" | "control" | "kontrol" | "denetim" | "strg" => CTRL,
        "shift" | "ustkrkt" | "ustkarakter" => SHIFT,
        "alt" | "option" => ALT,
        "win" | "windows" | "super" | "meta" | "cmd" => WIN,
        _ => return None,
    })
}

fn named(name: &str) -> Option<u16> {
    if let Some(n) = name.strip_prefix('f').and_then(|n| n.parse::<u16>().ok()) {
        return (1..=24).contains(&n).then(|| VK_F1.0 + n - 1);
    }
    Some(
        match name {
            "enter" | "return" | "gir" | "giris" => VK_RETURN,
            "tab" | "sekme" => VK_TAB,
            "esc" | "escape" | "kacis" => VK_ESCAPE,
            "space" | "bosluk" => VK_SPACE,
            "backspace" | "geri" | "gerisil" => VK_BACK,
            "delete" | "del" | "sil" => VK_DELETE,
            "insert" | "ins" | "ekle" => VK_INSERT,
            "home" | "bas" => VK_HOME,
            "end" | "son" => VK_END,
            "pageup" | "pgup" | "sayfayukari" => VK_PRIOR,
            "pagedown" | "pgdn" | "pgdown" | "sayfaasagi" => VK_NEXT,
            "up" | "arrowup" | "yukari" => VK_UP,
            "down" | "arrowdown" | "asagi" => VK_DOWN,
            "left" | "arrowleft" | "sol" => VK_LEFT,
            "right" | "arrowright" | "sag" => VK_RIGHT,
            "capslock" | "caps" | "buyukharf" => VK_CAPITAL,
            "numlock" => VK_NUMLOCK,
            "scrolllock" => VK_SCROLL,
            "printscreen" | "prtsc" | "prtscn" | "ekranyazdir" => VK_SNAPSHOT,
            "pause" => VK_PAUSE,
            "plus" | "arti" => VK_ADD,
            "minus" | "eksi" => VK_SUBTRACT,
            "menu" | "apps" | "contextmenu" => VK_APPS,
            "volumeup" | "sesac" => VK_VOLUME_UP,
            "volumedown" | "seskis" => VK_VOLUME_DOWN,
            "mute" | "volumemute" | "sessiz" => VK_VOLUME_MUTE,
            "playpause" | "oynat" => VK_MEDIA_PLAY_PAUSE,
            "nexttrack" | "sonraki" => VK_MEDIA_NEXT_TRACK,
            "prevtrack" | "onceki" => VK_MEDIA_PREV_TRACK,
            _ => return None,
        }
        .0,
    )
}

/// "Yukarı", "PAGE_UP", "Üst Karakter" -> "yukari", "pageup", "ustkarakter".
fn fold(s: &str) -> String {
    s.chars()
        .filter(|c| !matches!(c, ' ' | '_' | '-'))
        .filter_map(|c| match c {
            'ı' | 'I' | 'İ' => Some('i'),
            '\u{307}' => None,
            c => Some(match c.to_lowercase().next().unwrap_or(c) {
                'ş' => 's',
                'ğ' => 'g',
                'ü' => 'u',
                'ö' => 'o',
                'ç' => 'c',
                c => c,
            }),
        })
        .collect()
}

/// `scan`: VkKeyScanExW (dusuk bayt tus, yuksek bayt 1=shift 2=ctrl 4=alt; -1 yok).
pub(crate) fn parse(combo: &str, scan: impl Fn(char) -> i16) -> Result<Combo> {
    let bad = || Error::Unsupported(format!("tus birlesimi: {combo}"));
    let text = combo.trim();
    // "ctrl++" ve "+": son arti, tusun kendisidir.
    let (head, plus) = match text.strip_suffix('+') {
        Some("") => ("", true),
        Some(h) => (h.trim_end().strip_suffix('+').ok_or_else(bad)?, true),
        None => (text, false),
    };
    let mut parts: Vec<&str> = if head.is_empty() { vec![] } else { head.split('+').map(str::trim).collect() };
    if plus {
        parts.push("+");
    }
    if parts.is_empty() {
        return Err(bad());
    }

    let mut mods: Vec<u16> = Vec::new();
    let mut main: Option<&str> = None;
    for p in parts {
        match modifier(&fold(p)) {
            Some(m) if !mods.contains(&m) => mods.push(m),
            Some(_) => return Err(bad()),
            None if main.is_none() && !p.is_empty() => main = Some(p),
            None => return Err(bad()),
        }
    }
    let key = match main {
        None => None,
        Some(p) => {
            let mut it = p.chars();
            match (it.next(), it.next()) {
                (Some(c), None) => {
                    if mods.is_empty() && !c.is_ascii_alphanumeric() {
                        return if c.is_control() { Err(bad()) } else { Ok(Combo::Char(c)) };
                    }
                    Some(char_key(c, &mut mods, scan).ok_or_else(bad)?)
                }
                _ => Some(named(&fold(p)).ok_or_else(bad)?),
            }
        }
    };
    if mods.contains(&CTRL) && mods.contains(&ALT) && key == Some(VK_DELETE.0) {
        return Err(Error::Blocked("ctrl+alt+del gonderilmez".into()));
    }
    let mut keys: Vec<u16> = ORDER.into_iter().filter(|m| mods.contains(m)).collect();
    keys.extend(key);
    Ok(Combo::Keys(keys))
}

fn char_key(c: char, mods: &mut Vec<u16>, scan: impl Fn(char) -> i16) -> Option<u16> {
    // Kisayollar VK koduyla taninir: ctrl+i her duzende VK_I'dir (Turkce Q'da "ı" tusu).
    let shortcut = mods.iter().any(|&m| m != SHIFT);
    if c.is_ascii_digit() && (shortcut || !mods.is_empty()) || c.is_ascii_alphabetic() && shortcut {
        return Some(c.to_ascii_uppercase() as u16);
    }
    // Birlesimlerde buyuk/kucuk harf farki yok; "I" ingilizce adlandirmadir.
    let lower = match c {
        'İ' => 'i',
        c if c.is_ascii() => c.to_ascii_lowercase(),
        c => c.to_lowercase().next()?,
    };
    let code = scan(lower);
    if code == -1 {
        return c.is_ascii_alphanumeric().then(|| c.to_ascii_uppercase() as u16);
    }
    let (vk, state) = (code as u16 & 0xFF, code as u16 >> 8);
    if state & !1 != 0 {
        return None; // AltGr isteyen isaret kisayolu degistirir.
    }
    if state & 1 != 0 && !mods.contains(&SHIFT) {
        mods.push(SHIFT);
    }
    Some(vk)
}

/// Tarama kodunda E0 oneki isteyen tuslar (ok tuslari, sag taraftakiler, medya).
pub(crate) fn extended(vk: u16, scan: u32) -> bool {
    scan & 0xFF00 == 0xE000
        || matches!(vk, 0x21..=0x28 | 0x2C..=0x2E | 0x5B..=0x5D | 0x90 | 0xA3 | 0xA5 | 0xA6..=0xB7)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Turkce Q'nun ilgili parcasi.
    fn trq(c: char) -> i16 {
        match c {
            'i' => 0xDE,
            'ı' => 0x49,
            'ş' => 0xBA,
            'a'..='z' => c.to_ascii_uppercase() as i16,
            '0'..='9' => c as i16,
            '/' => 0x137,
            '?' => 0x1BF,
            '+' => 0x134,
            '.' => 0xBE,
            '@' => 0x651,
            _ => -1,
        }
    }
    fn keys(s: &str) -> Vec<u16> {
        match parse(s, trq).unwrap() {
            Combo::Keys(k) => k,
            c => panic!("{c:?}"),
        }
    }

    #[test]
    fn temel_birlesimler() {
        assert_eq!(keys("ctrl+s"), [CTRL, 0x53]);
        assert_eq!(keys(" Shift + CTRL + T "), [CTRL, SHIFT, 0x54]);
        assert_eq!(keys("alt+f4"), [ALT, 0x73]);
        assert_eq!(keys("win"), [WIN]);
        assert_eq!(keys("win+d"), [WIN, 0x44]);
        assert_eq!(keys("ctrl+1"), [CTRL, 0x31]);
        assert_eq!(keys("f24"), [0x87]);
        assert_eq!(keys("a"), [0x41]);
    }

    #[test]
    fn turkce_adlar() {
        for (name, vk) in [("sil", 0x2E), ("Yukarı", 0x26), ("YUKARI", 0x26), ("aşağı", 0x28), ("Boşluk", 0x20),
            ("Giriş", 0x0D), ("sağ", 0x27), ("page_up", 0x21), ("Esc", 0x1B)] {
            assert_eq!(keys(name), [vk], "{name}");
        }
    }

    #[test]
    fn turkce_q_duzeni() {
        assert_eq!(keys("ctrl+i"), [CTRL, 0x49], "kisayol VK_I ister");
        assert_eq!(keys("i"), [0xDE], "tek basina i harfi i tusudur");
        assert_eq!(keys("ctrl+ş"), [CTRL, 0xBA]);
        assert_eq!(keys("ctrl+Ş"), [CTRL, 0xBA]);
        assert_eq!(keys("ctrl+/"), [CTRL, SHIFT, 0x37]);
        assert_eq!(keys("ctrl+."), [CTRL, 0xBE]);
        assert_eq!(keys("ctrl++"), [CTRL, SHIFT, 0x34]);
        assert!(parse("ctrl+@", trq).is_err(), "AltGr isteyen isaret");
        for c in ["@", "+", "?", "ş"] {
            assert_eq!(parse(c, trq).unwrap(), Combo::Char(c.chars().next().unwrap()));
        }
    }

    #[test]
    fn reddedilenler() {
        for s in ["ctrl+alt+del", "Ctrl+Alt+Sil", "alt+control+shift+delete"] {
            assert!(matches!(parse(s, trq), Err(Error::Blocked(_))), "{s}");
        }
        for s in ["", " ", "ctrl+", "ctrl+a+b", "ctrl+ctrl+a", "f25", "f0", "yokboyle", "+a", "a+", "\n"] {
            assert!(matches!(parse(s, trq), Err(Error::Unsupported(_))), "{s:?}");
        }
    }

    #[test]
    fn arti_ve_eksi_adla_da_taninir() {
        assert_eq!(named("plus"), Some(VK_ADD.0));
        assert_eq!(named("minus"), Some(VK_SUBTRACT.0));
    }
}
