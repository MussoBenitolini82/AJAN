//! Guvenilmeyen metni gosterime hazirlar: gorunmez ve yon degistiren karakterler kodlariyla yazilir.

/// Ekranda iz birakmayan ya da sirayi bozan karakterler.
fn hidden(c: char) -> bool {
    matches!(c as u32,
        0x80..=0xA0 | 0xAD | 0x34F | 0x61C | 0x115F..=0x1160 | 0x1680 | 0x17B4..=0x17B5 | 0x180B..=0x180F
        | 0x2000..=0x200F | 0x2028..=0x202F | 0x205F..=0x206F | 0x2800 | 0x3000 | 0x3164
        | 0xFE00..=0xFE0F | 0xFEFF | 0xFFA0 | 0xFFF0..=0xFFFB | 0x1D173..=0x1D17A | 0xE0000..=0xE0FFF)
}

/// Satir sonlari korunur; baska hicbir denetim karakteri gizli kalmaz.
pub(crate) fn visible(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut it = text.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '\n' => out.push('\n'),
            '\r' if it.peek() == Some(&'\n') => {}
            '\t' => out.push_str("⇥   "),
            '\u{7f}' => out.push('␡'),
            c if (c as u32) < 0x20 => out.extend(char::from_u32(0x2400 + c as u32)),
            c if hidden(c) => out.push_str(&format!("⟨U+{:04X}⟩", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// Tek satirlik kisa etiket; fazlasi uc nokta olur.
pub(crate) fn one_line(text: &str, max: usize) -> String {
    let s = visible(text.trim()).replace('\n', " ");
    if s.chars().count() <= max {
        return s;
    }
    s.chars().take(max.saturating_sub(1)).chain(['…']).collect()
}

pub(crate) fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().filter(|&u| u != 0).chain([0]).collect()
}

/// NUL ile biten sabit alana, vekil ciftini bolmeden kopyalar.
pub(crate) fn fit<const N: usize>(s: &str) -> [u16; N] {
    let (mut out, mut n) = ([0u16; N], 0);
    for c in s.chars() {
        if n + c.len_utf16() >= N {
            break;
        }
        n += c.encode_utf16(&mut out[n..]).len();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gizli_karakterler_gorunur() {
        assert_eq!(visible("a\u{202E}b"), "a⟨U+202E⟩b");
        assert_eq!(visible("x\u{200B}\u{2066}\u{FEFF}"), "x⟨U+200B⟩⟨U+2066⟩⟨U+FEFF⟩");
        assert_eq!(visible("\0\u{1b}[2J\u{7f}\u{9b}"), "␀␛[2J␡⟨U+009B⟩");
        assert_eq!(visible("bir\r\niki\rüç\tson"), "bir\niki␍üç⇥   son");
        assert_eq!(visible("\u{E0041}\u{2028}\u{A0}"), "⟨U+E0041⟩⟨U+2028⟩⟨U+00A0⟩");
        let tr = "Şifreli ığdır ÇÖĞÜŞİ 😀 日本";
        assert_eq!(visible(tr), tr);
    }
    #[test]
    fn kisaltma() {
        assert_eq!(one_line("  Dosyayı\nkaydet ", 40), "Dosyayı kaydet");
        assert_eq!(one_line("abcdef", 4), "abc…");
    }
    #[test]
    fn sabit_alan() {
        let a: [u16; 4] = fit("ab😀");
        assert_eq!(a, [97, 98, 0, 0]);
        assert_eq!(wide("a\0b"), [97, 98, 0]);
    }
}
