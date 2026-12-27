//! Sik duyulan sabit uygulama ve site adlarini ayni is parcaciginda tekrar cozmeyelim.
//! Yalniz sinif saklanir. Izinler, mesguliyet ve calistirma sonucu her seferinde yeniden denetlenir.
use crate::aninda::AnindaKomut;
use std::cell::RefCell;

const KAPASITE: usize = 24;
const AZAMI_BAYT: usize = 96;

struct Kayit {
    metin: Box<str>,
    komut: AnindaKomut,
    siklik: u8,
}

thread_local! {
    static BELLEK: RefCell<Vec<Kayit>> = const { RefCell::new(Vec::new()) };
}

pub(crate) fn coz(metin: &str, sinifla: impl FnOnce(&str) -> Option<AnindaKomut>) -> Option<AnindaKomut> {
    if metin.len() > AZAMI_BAYT {
        return sinifla(metin);
    }
    let bilinen = BELLEK.with_borrow_mut(|liste| {
        let kayit = liste.iter_mut().find(|k| k.metin.as_ref() == metin)?;
        kayit.siklik = kayit.siklik.saturating_add(1);
        Some(kayit.komut)
    });
    if bilinen.is_some() {
        return bilinen;
    }
    let komut = sinifla(metin)?;
    if matches!(komut, AnindaKomut::UygulamaAc(_) | AnindaKomut::UrlAc(..) | AnindaKomut::TarayicidaAc(..)) {
        BELLEK.with_borrow_mut(|liste| {
            if liste.len() == KAPASITE {
                // Yer daralinca en seyrek olani cikar. Eski aliskanliklar zamanla yer acsin.
                let i = liste.iter().enumerate().min_by_key(|(_, k)| k.siklik).unwrap().0;
                liste.remove(i);
                for k in liste.iter_mut() {
                    k.siklik /= 2;
                }
            }
            liste.push(Kayit { metin: metin.into(), komut, siklik: 1 });
        });
    }
    Some(komut)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::aninda::{dene_calistir, sinifla};

    #[test]
    fn ayni_komut_tekrar_cozulmez_ama_izin_yenilenir() {
        BELLEK.with_borrow_mut(Vec::clear);
        let m = "Chrome'u aç";
        let chrome = Some(AnindaKomut::UygulamaAc("Chrome"));
        assert_eq!(sinifla(m), chrome);
        assert_eq!(coz(m, |_| panic!("tekrar ayrıştırıldı")), chrome);
        assert_eq!(dene_calistir(m, Some("durdu")).as_deref(), Some("durdu"));
        assert_eq!(dene_calistir(m, Some("göster")).as_deref(), Some("göster"));
        assert_eq!(sinifla("Chrome'u aç yok vazgeçtim"), None);
        assert_eq!(sinifla("Chrome'u açma"), None);
        let cift = "Chrome'u aç ve YouTube'a gir";
        assert!(matches!(sinifla(cift), Some(AnindaKomut::TarayicidaAc(..))));
        assert_eq!(dene_calistir(cift, Some("sınırlı")).as_deref(), Some("sınırlı"));
    }

    #[test]
    fn serbest_metin_sistem_komutu_ve_uzun_metin_saklanmaz() {
        BELLEK.with_borrow_mut(Vec::clear);
        assert_eq!(sinifla("kişisel not"), None);
        assert_eq!(sinifla("ekranı kilitle"), Some(AnindaKomut::EkraniKilitle));
        let uzun = "a".repeat(AZAMI_BAYT + 1);
        let _ = coz(&uzun, |_| Some(AnindaKomut::UygulamaAc("Chrome")));
        BELLEK.with_borrow(|liste| assert!(liste.is_empty()));
    }

    #[test]
    fn dolunca_sik_kullanilan_kalir() {
        BELLEK.with_borrow_mut(Vec::clear);
        let m = "YouTube'u aç";
        for _ in 0..5 {
            assert!(matches!(sinifla(m), Some(AnindaKomut::UrlAc(..))));
        }
        for n in 0..KAPASITE {
            let _ = coz(&format!("test{n}"), |_| Some(AnindaKomut::UygulamaAc("Chrome")));
        }
        BELLEK.with_borrow(|liste| {
            assert_eq!(liste.len(), KAPASITE);
            assert!(liste.iter().any(|k| k.metin.as_ref() == m));
            assert!(!liste.iter().any(|k| k.metin.as_ref() == "test0"));
        });
    }
}
