//! "ctrl+alt+space" -> RegisterHotKey degerleri.
use windows::Win32::UI::Input::KeyboardAndMouse::*;

pub(crate) fn parse(combo: &str) -> Result<(HOT_KEY_MODIFIERS, u32), String> {
    let bad = |why: &str| Err(format!("geçersiz kısayol \"{combo}\": {why}"));
    let (mut mods, mut key) = (HOT_KEY_MODIFIERS(0), None);
    for part in combo.split('+').map(|p| p.trim().replace('İ', "i").to_lowercase()) {
        mods |= match part.as_str() {
            "ctrl" | "control" => MOD_CONTROL,
            "alt" => MOD_ALT,
            "shift" => MOD_SHIFT,
            "win" => MOD_WIN,
            other => {
                let Some(vk) = key_code(other) else { return bad("bilinmeyen tuş") };
                if key.replace(vk).is_some() {
                    return bad("birden çok tuş");
                }
                continue;
            }
        };
    }
    match key {
        None => bad("tuş yok"),
        // Degistiricisiz harf, butun sistemde yazmayi bozar.
        Some(vk) if (mods.0 & !MOD_SHIFT.0) == 0 && !(0x70..=0x87).contains(&vk) => bad("Ctrl, Alt veya Win gerekli"),
        Some(vk) => Ok((mods, vk)),
    }
}

fn key_code(k: &str) -> Option<u32> {
    let vk = match k {
        "space" | "boşluk" | "bosluk" => VK_SPACE,
        "enter" => VK_RETURN,
        "tab" => VK_TAB,
        "home" => VK_HOME,
        "end" => VK_END,
        "insert" => VK_INSERT,
        "pause" => VK_PAUSE,
        _ => {
            if let Some(n) = k.strip_prefix('f').and_then(|n| n.parse::<u32>().ok()) {
                return (1..=24).contains(&n).then_some(0x6F + n);
            }
            let b = k.as_bytes();
            return (b.len() == 1 && b[0].is_ascii_alphanumeric()).then(|| u32::from(b[0].to_ascii_uppercase()));
        }
    };
    Some(u32::from(vk.0))
}

/// "ctrl+alt+space" -> "Ctrl+Alt+Boşluk"
pub(crate) fn pretty(combo: &str) -> String {
    let one = |p: &str| {
        let p = p.trim().replace('İ', "i").to_lowercase();
        if matches!(p.as_str(), "space" | "bosluk" | "boşluk") {
            return "Boşluk".to_owned();
        }
        let mut c = p.chars();
        c.next().map_or(String::new(), |f| f.to_ascii_uppercase().to_string() + c.as_str())
    };
    combo.split('+').map(one).collect::<Vec<_>>().join("+")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cozumler() {
        assert_eq!(parse("ctrl+alt+space"), Ok((MOD_CONTROL | MOD_ALT, 0x20)));
        assert_eq!(parse("Win + J"), Ok((MOD_WIN, 0x4A)));
        assert_eq!(parse("WİN+SHİFT+J"), Ok((MOD_WIN | MOD_SHIFT, 0x4A)));
        assert_eq!(parse("f9"), Ok((HOT_KEY_MODIFIERS(0), 0x78)));
        assert_eq!(pretty("ctrl+alt+space"), "Ctrl+Alt+Boşluk");
    }
    #[test]
    fn reddeder() {
        for s in ["", "ctrl", "a", "shift+a", "ctrl+a+b", "ctrl+ş", "f25", "ctrl+f0"] {
            assert!(parse(s).is_err(), "{s}");
        }
    }
}
