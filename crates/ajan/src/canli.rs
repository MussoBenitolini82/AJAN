//! Canli oturum yalniz acik kullanici komutuyla baslar, ayara veya diske yazilmaz.
use std::sync::atomic::{AtomicU8, Ordering::SeqCst};

static KIP: AtomicU8 = AtomicU8::new(0);

#[derive(Debug, PartialEq)]
pub enum Komut {
    Ac,
    Ogretmen,
    Kapat,
    Durum,
    Yardim,
}

pub fn komut(metin: &str, sesli: bool) -> Option<Komut> {
    let kat = guvenlik::fold(metin.trim());
    let s = kat.trim_end_matches(['.', '!', '?']).trim();
    // Yalniz cumlenin tamami eslesirse; icinde gecmesi yetmez.
    let s = s.strip_prefix("ajan").map_or(s, |k| k.trim_start_matches([',', ' ']));
    Some(match s {
        "/canli" | "/canli ac" | "/canli baslat" if !sesli => Komut::Ac,
        "/canli ogretmen" if !sesli => Komut::Ogretmen,
        "/canli kapat" | "/canli bitir" => Komut::Kapat,
        "/canli durum" => Komut::Durum,
        "canli kontrol ac" | "canli kontrolu ac" | "canli kontrolu baslat" | "canli kontrole gec" | "canli kontrol modunu ac"
        | "canli kontrol moduna gec" | "canli modu ac" | "canli moda gec" => Komut::Ac,
        "ogretmen modu" | "ogretmen modunu ac" | "ogretmen modunu baslat" | "ogretmen moduna gec" => Komut::Ogretmen,
        "canli kontrol kapat" | "canli kontrolu kapat" | "canli kontrolu bitir" | "canli kontrol modunu kapat" | "canli modu kapat"
        | "canli moddan cik" | "ogretmen modunu kapat" | "ogretmen modunu bitir" | "ogretmen modundan cik" => Komut::Kapat,
        "canli kontrol acik mi" | "canli mod acik mi" | "ogretmen modu acik mi" => Komut::Durum,
        _ if s.starts_with("/canli ") => Komut::Yardim,
        _ => return None,
    })
}

pub fn kip() -> u8 {
    KIP.load(SeqCst)
}
pub fn acik() -> bool {
    kip() != 0
}
pub fn ogretmen() -> bool {
    kip() == 2
}
pub fn kapat() {
    KIP.store(0, SeqCst);
}
pub fn baslat(ogret: bool) {
    KIP.store(if ogret { 2 } else { 1 }, SeqCst);
    crate::canli_ekran::baslat();
}
pub fn ekran_ozeti() -> String {
    if !acik() {
        return String::new();
    }
    format!(
        "Ekran değişim sayacı {}. {}",
        crate::canli_ekran::surum(),
        crate::canli_ekran::ozet()
    )
}
pub fn durum() -> String {
    match kip() {
        1 => format!("Canlı Kontrol açık. Mikrofon ve ekran takibi etkin. {} Çıkmak için “canlı kontrolü kapat” de veya iki kez Esc'ye bas.", ekran_ozeti()),
        2 => "Öğretmen açık. Mikrofon ve ekran takibi etkin. Ekranı işaretler, tıklamaz. Çıkmak için “öğretmen modunu kapat” de.".into(),
        _ => "Canlı Kontrol kapalı. Başlatmak için “canlı kontrolü aç” ya da “öğretmen modunu aç” de.".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn yalniz_tam_acik_komut() {
        assert_eq!(komut("/canlı aç", false), Some(Komut::Ac));
        assert_eq!(komut("/canli öğretmen", false), Some(Komut::Ogretmen));
        assert_eq!(komut("/canli kapat", false), Some(Komut::Kapat));
        assert_eq!(komut("/canli durum", false), Some(Komut::Durum));
        assert_ne!(komut("/canli ac", true), Some(Komut::Ac));
        for sesli in [false, true] {
            assert_eq!(komut("Canlı kontrolü aç.", sesli), Some(Komut::Ac));
            assert_eq!(komut("Ajan, öğretmen moduna geç", sesli), Some(Komut::Ogretmen));
            assert_eq!(komut("canlı kontrolü kapat", sesli), Some(Komut::Kapat));
        }
        for m in [
            "canlı",
            "canlı konuşmayı aç",
            "Ali'ye canlı kontrolü aç yaz",
            "canlı kontrolü açma",
            "ajanda",
            "Ali'ye /canli ac yaz",
            "/canlilik",
        ] {
            assert_eq!(komut(m, false), None);
        }
    }
}
