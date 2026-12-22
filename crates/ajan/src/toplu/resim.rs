//! Toplu küçültme ve dönüştürme. Yeni dosyalar alt klasöre yazılır; özgün resimler değişmez.
use super::adlandir::exif_bolumu;
#[cfg(windows)]
use super::adlandir::yan_mi;
use crate::araclar::GorselIslem;
use std::path::Path;

pub const TURLER: [&str; 6] = ["jpg", "jpeg", "png", "bmp", "tif", "tiff"];

/// Yazılacak uzantı; `None` ise bu dosyada yapılacak iş yok.
pub fn cikti_uzantisi(uzanti: &str, islem: GorselIslem) -> Option<&'static str> {
    let jpg = matches!(uzanti, "jpg" | "jpeg");
    match islem {
        GorselIslem::Jpg => (!jpg).then_some("jpg"),
        GorselIslem::Png => (uzanti != "png").then_some("png"),
        GorselIslem::Kucult(_) => Some(match uzanti {
            "bmp" => "bmp",
            _ if jpg => "jpg",
            _ => "png",
        }),
    }
}

/// Dönen: (dosya yazıldı mı, resim yan durabilir mi). Zaten küçük olan yazılmaz.
#[cfg(windows)]
pub fn isle(kaynak: &Path, hedef: &Path, uzanti: &str, islem: GorselIslem) -> Result<(bool, bool), String> {
    let genislik = if let GorselIslem::Kucult(g) = islem { Some(g) } else { None };
    let s = crate::gorsel::donustur(kaynak, uzanti, genislik)?;
    if s.bayt.is_empty() {
        return Ok((false, false));
    }
    let bas = {
        use std::io::Read;
        let mut b = Vec::new();
        std::fs::File::open(kaynak).and_then(|d| d.take(256 * 1024).read_to_end(&mut b)).map_err(|e| format!("okunamadı: {e}"))?;
        b
    };
    let exif = exif_bolumu(&bas).map(|(x, y)| &bas[x..y]);
    let mut bayt = s.bayt;
    let mut yan = false;
    if let Some(e) = exif {
        if uzanti == "jpg" {
            bayt = exif_ekle(bayt, e);
        } else {
            yan = yan_mi(&e[10..]);
        }
    }
    std::fs::write(hedef, bayt).map_err(|e| format!("yazılamadı: {e}"))?;
    Ok((true, yan))
}

#[cfg(not(windows))]
pub fn isle(_: &Path, _: &Path, _: &str, _: GorselIslem) -> Result<(bool, bool), String> {
    Err("Görsel dönüştürme bu platformda desteklenmiyor.".into())
}

/// Çekim tarihi ve yön kaybolmasın: yön silinirse telefon fotoğrafı yan döner.
#[cfg_attr(not(windows), allow(dead_code))]
fn exif_ekle(mut jpeg: Vec<u8>, exif: &[u8]) -> Vec<u8> {
    if exif_bolumu(&jpeg).is_some() || !jpeg.starts_with(&[0xFF, 0xD8]) {
        return jpeg;
    }
    // JFIF başlığı ilk bölüm olmalı; varsa arkasına.
    let yer = match jpeg.get(2..6) {
        Some([0xFF, 0xE0, a, b]) => 4 + usize::from(u16::from_be_bytes([*a, *b])),
        _ => 2,
    };
    if yer <= jpeg.len() {
        jpeg.splice(yer..yer, exif.iter().copied());
    }
    jpeg
}
