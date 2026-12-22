//! Ekrandan gelen metni tek satirda, sahte satir uretemeyecek bicimde gosterir.

fn unsafe_char(c: char) -> bool {
    c.is_control()
        || matches!(c as u32,
            0xAD | 0x61C | 0x180E | 0x200B..=0x200F | 0x2028..=0x202E | 0x2060..=0x206F
            | 0xFE00..=0xFE0F | 0xFEFF | 0xFFF9..=0xFFFB | 0xE0000..=0xE0FFF)
}

/// Denetim, yon ve gorunmez karakterleri `\u{..}` yapar; tirnagi kacirir; `max` karakterde keser.
pub fn escape(s: &str, max: usize) -> String {
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i == max {
            out.push('…');
            break;
        }
        match c {
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if unsafe_char(c) => out.push_str(&format!("\\u{{{:x}}}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

const EN_UZUN_SATIR: usize = 1200;

/// Hata gibi kendi cumlelerimiz: yalniz tehlikeli karakterler kacirilir. Kesilen satir belli edilir.
pub fn line(s: &str) -> String {
    let mut c = s.chars();
    let mut out: String = c
        .by_ref()
        .take(EN_UZUN_SATIR)
        .map(|c| if unsafe_char(c) { format!("\\u{{{:x}}}", c as u32) } else { c.to_string() })
        .collect();
    if c.next().is_some() {
        out.push_str("… [satır kesildi]");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn satir_uydurulamaz() {
        let e = escape("Tamam\"\r\n9 button \"Sil\u{202e}\u{2028}\u{85}\u{e0041}\\", 100);
        assert!(!e.chars().any(unsafe_char));
        assert!(e.starts_with("Tamam\\\"\\r\\n9") && e.ends_with("\\\\"));
        assert_eq!(escape("şğıİ", 10), "şğıİ");
        assert_eq!(escape("abcdef", 3), "abc…");
        assert!(!line("a\nb").contains('\n'));
    }

    #[test]
    fn kesilen_satir_belli_olur() {
        let tam = "ş".repeat(EN_UZUN_SATIR);
        assert_eq!(line(&tam), tam);
        assert_eq!(line(&format!("{tam}x")), format!("{tam}… [satır kesildi]"));
    }
}
