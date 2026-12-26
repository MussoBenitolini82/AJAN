//! Hangi ogelerin hangi sirayla verilecegi: Windows cagrisi yapmayan saf kararlar.
use ortak::{Element, ElementAct, Rect};

/// Ad ve deger bu kadar karakterde kesilir.
const EN_UZUN: usize = 200;

/// Bir UIA dugumunun onbellekten okunan hali.
#[derive(Debug, Clone, Default)]
pub struct Dugum {
    pub ust: Option<usize>,
    pub tip: i32,
    pub ad: String,
    pub rect: Rect,
    pub etkin: bool,
    pub odakli: bool,
    pub odaklanir: bool,
    pub parola: bool,
    pub disarida: bool,
    pub invoke: bool,
    pub toggle: bool,
    pub select: bool,
    /// ExpandCollapseState; desen yoksa None.
    pub acilir: Option<i32>,
    pub deger: bool,
    pub salt_okunur: bool,
    pub izgara: bool,
}

/// UIA ControlType -> sozlesmedeki rol; None: hic listelenmez (kaydirma cubugu, ayirici...).
pub fn rol(d: &Dugum) -> Option<&'static str> {
    Some(match d.tip {
        50000 | 50031 => "button",
        50002 => "checkbox",
        50003 => "combobox",
        50004 => "field",
        50005 => "link",
        50006 => "image",
        50007 | 50024 => "row",
        50029 if d.izgara => "cell",
        50029 => "row",
        50011 => "menuitem",
        50013 => "radio",
        50015 | 50016 => "slider",
        50019 => "tab",
        50020 | 50022 => "text",
        50030 => "document",
        50032 => "window",
        50035 => "cell",
        50014 | 50027 | 50037 | 50038 => return None,
        _ => "group",
    })
}

pub fn eylemler(d: &Dugum) -> Vec<ElementAct> {
    if !d.etkin {
        return Vec::new();
    }
    [
        (d.invoke, ElementAct::Invoke),
        (d.toggle, ElementAct::Toggle),
        (d.select, ElementAct::Select),
        // 0 kapali, 1 acik, 2 yari acik, 3 yaprak
        (matches!(d.acilir, Some(0 | 2)), ElementAct::Expand),
        (matches!(d.acilir, Some(1 | 2)), ElementAct::Collapse),
        (d.deger && !d.salt_okunur && !d.parola, ElementAct::SetValue),
        (d.odaklanir, ElementAct::Focus),
    ]
    .into_iter()
    .filter_map(|(var, e)| var.then_some(e))
    .collect()
}

/// Degeri okunabilecek duz metin alani; parola asla.
pub fn deger_okunur(d: &Dugum) -> bool {
    d.deger && !d.parola && matches!(d.tip, 50003 | 50004 | 50030)
}

/// Bosluklari sadelestirir, uzun metni keser.
pub fn ad_kirp(s: &str) -> String {
    let mut out = String::new();
    for k in s.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(k);
        if out.chars().nth(EN_UZUN).is_some() {
            break;
        }
    }
    deger_kirp(&out)
}

pub fn deger_kirp(s: &str) -> String {
    match s.char_indices().nth(EN_UZUN) {
        Some((i, _)) => format!("{}…", &s[..i]),
        None => s.to_owned(),
    }
}

pub fn kesisim(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.max(b.x), a.y.max(b.y));
    let sag = (a.x.saturating_add(a.w)).min(b.x.saturating_add(b.w));
    let alt = (a.y.saturating_add(a.h)).min(b.y.saturating_add(b.h));
    Rect { x, y, w: sag.saturating_sub(x).max(0), h: alt.saturating_sub(y).max(0) }
}

/// Ogenin gorunen parcasi: merkezi tiklanabilir olsun diye pencereye kirpilir. Pencereden tasan
/// acilir listeler yalniz ekrana kirpilir. Gorunmuyorsa None.
pub fn gorunen(d: &Dugum, pencere: Rect, ekran: Rect) -> Option<Rect> {
    // Simge durumundaki pencerenin alani bostur; eski yerler baska pencerenin ustune duser.
    if d.disarida || d.rect.is_empty() || pencere.is_empty() {
        return None;
    }
    let ic = kesisim(d.rect, pencere);
    let r = kesisim(if ic.is_empty() { d.rect } else { ic }, ekran);
    (!r.is_empty()).then_some(r)
}

fn etkilesimli(d: &Dugum, rol: &str) -> bool {
    matches!(rol, "button" | "field" | "link" | "tab" | "menuitem" | "checkbox" | "radio" | "combobox" | "slider")
        || eylemler(d).iter().any(|e| *e != ElementAct::Focus)
}

fn listelenir(hepsi: &[Dugum], i: usize) -> bool {
    let d = &hepsi[i];
    // Kok pencerenin kendisi listelenmez.
    let (Some(r), Some(_)) = (rol(d), d.ust) else { return false };
    let adli = !d.ad.is_empty();
    match r {
        "group" | "row" | "cell" => adli && etkilesimli(d, r),
        "window" => adli,
        // Dugmenin icindeki ayni yazi ikinci kez verilmez.
        "text" | "image" => adli && !ust_ayni_adli(hepsi, i),
        "document" => adli || etkilesimli(d, r),
        _ => true,
    }
}

fn ust_ayni_adli(hepsi: &[Dugum], i: usize) -> bool {
    let mut ust = hepsi[i].ust;
    for _ in 0..4 {
        let Some(u) = ust else { return false };
        let d = &hepsi[u];
        if rol(d).is_some_and(|r| r != "document" && etkilesimli(d, r)) && d.ad.contains(&hepsi[i].ad) {
            return true;
        }
        ust = d.ust;
    }
    false
}

/// Verilecek ogeler (dizin, gorunen alan), okuma sirasinda. Yer yetmezse etkilesimliler once gelir.
pub fn sec(hepsi: &[Dugum], pencere: Rect, ekran: Rect, limit: usize) -> Vec<(usize, Rect)> {
    let mut v: Vec<(usize, Rect)> = (0..hepsi.len())
        .filter(|&i| listelenir(hepsi, i))
        .filter_map(|i| Some((i, gorunen(&hepsi[i], pencere, ekran)?)))
        .collect();
    okuma_sirasi(&mut v);
    if v.len() > limit {
        let (mut once, sonra): (Vec<_>, Vec<_>) =
            v.into_iter().partition(|(i, _)| rol(&hepsi[*i]).is_some_and(|r| etkilesimli(&hepsi[*i], r)));
        once.extend(sonra);
        once.truncate(limit);
        v = once;
        okuma_sirasi(&mut v);
    }
    v
}

/// Once satirlar (ust kenara gore), satir icinde soldan saga; esitlikte agac sirasi.
fn okuma_sirasi(v: &mut [(usize, Rect)]) {
    v.sort_by_key(|(i, r)| (r.y, r.x, *i));
    let mut bas = 0;
    while bas < v.len() {
        let ilk = v[bas].1;
        // Yuksek kaplar (belge, liste) satiri genisletmesin.
        let sinir = ilk.y.saturating_add((ilk.h.min(40) / 2).max(1));
        let son = bas + v[bas..].iter().take_while(|(_, r)| r.y < sinir).count().max(1);
        v[bas..son].sort_by_key(|(i, r)| (r.x, r.y, *i));
        bas = son;
    }
}

/// Canli dugum, daha once verilen ogeyle ayni sey mi? Yer degisebilir, kimlik degisemez.
pub fn ayni_oge(eski: &Element, canli: &Dugum) -> bool {
    rol_adi(canli) == eski.role && canli.ad == eski.name && canli.parola == eski.password
}

/// Tek oge sorularinda (nokta, odak) listelenmeyen turler de bir ad alir.
pub fn rol_adi(d: &Dugum) -> &'static str {
    rol(d).unwrap_or("group")
}

/// Yazilan ile okunan metin ayni mi (satir sonu bicimi onemsiz).
pub fn ayni_metin(a: &str, b: &str) -> bool {
    let d = |s: &str| s.replace("\r\n", "\n").replace('\r', "\n");
    let (a, b) = (d(a), d(b));
    a == b || a.trim_end_matches('\n') == b.trim_end_matches('\n')
}

#[cfg(test)]
mod tests {
    use super::*;

    const P: Rect = Rect { x: 0, y: 0, w: 1000, h: 800 };

    fn d(tip: i32, ad: &str, x: i32, y: i32) -> Dugum {
        Dugum { ust: Some(0), tip, ad: ad.into(), rect: Rect { x, y, w: 80, h: 20 }, etkin: true, ..Default::default() }
    }
    fn kok() -> Dugum {
        Dugum { ust: None, rect: P, ..d(50032, "kok", 0, 0) }
    }
    fn adlar(v: &[Dugum], limit: usize) -> Vec<String> {
        sec(v, P, P, limit).iter().map(|(i, _)| v[*i].ad.clone()).collect()
    }

    #[test]
    fn okuma_sirasi_satir_satir() {
        // Ayni satirda 3 piksel oynayan dugmeler soldan saga okunur.
        let v = [kok(), d(50000, "c", 300, 10), d(50000, "d", 0, 60), d(50000, "a", 0, 13), d(50000, "b", 100, 11)];
        assert_eq!(adlar(&v, 10), ["a", "b", "c", "d"]);
    }

    #[test]
    fn limit_etkilesimliyi_korur() {
        let v = [kok(), d(50020, "yazi", 0, 0), d(50020, "yazi2", 0, 40), d(50000, "dugme", 0, 80)];
        assert_eq!(adlar(&v, 2), ["yazi", "dugme"]);
        assert!(adlar(&v, 0).is_empty());
    }

    #[test]
    fn gereksizler_elenir() {
        let mut gizli = d(50000, "gizli", 0, 100);
        gizli.disarida = true;
        let mut bos = d(50000, "bos", 0, 100);
        bos.rect.w = 0;
        let mut ic = d(50020, "Kaydet", 5, 5);
        ic.ust = Some(1);
        let mut tiklanir = d(50026, "kart", 0, 200);
        tiklanir.invoke = true;
        let v = [
            kok(),
            d(50000, "Kaydet", 0, 0),
            ic,
            gizli,
            bos,
            d(50026, "grup", 0, 100),
            d(50014, "cubuk", 0, 100),
            d(50020, "", 0, 100),
            d(50000, "", 0, 150),
            tiklanir,
            d(50000, "uzak", 5000, 5000),
        ];
        assert_eq!(adlar(&v, 50), ["Kaydet", "", "kart"]);
    }

    #[test]
    fn kirpma_merkezi_icerde_tutar() {
        let mut a = d(50000, "a", 950, 790);
        a.rect.h = 100;
        assert_eq!(gorunen(&a, P, P), Some(Rect { x: 950, y: 790, w: 50, h: 10 }));
        assert_eq!(gorunen(&a, Rect::default(), P), None, "simge durumundaki pencere");
        // Pencereden tasan acilir liste ekranda kalir.
        let a = d(50007, "a", 100, 900);
        let ekran = Rect { x: -500, y: 0, w: 2000, h: 2000 };
        assert_eq!(gorunen(&a, P, ekran), Some(a.rect));
        // Soldaki monitorde eksi koordinat.
        let a = d(50000, "a", -400, 10);
        assert_eq!(gorunen(&a, Rect { x: -500, y: 0, w: 300, h: 300 }, ekran), Some(a.rect));
    }

    #[test]
    fn eylem_kurallari() {
        let mut a = Dugum { deger: true, odaklanir: true, ..d(50004, "a", 0, 0) };
        assert_eq!(eylemler(&a), [ElementAct::SetValue, ElementAct::Focus]);
        assert!(deger_okunur(&a));
        a.parola = true;
        assert_eq!(eylemler(&a), [ElementAct::Focus]);
        assert!(!deger_okunur(&a));
        a.parola = false;
        a.salt_okunur = true;
        assert_eq!(eylemler(&a), [ElementAct::Focus]);
        a.etkin = false;
        assert!(eylemler(&a).is_empty());
        let yaprak = Dugum { acilir: Some(3), ..d(50024, "a", 0, 0) };
        assert!(eylemler(&yaprak).is_empty());
        let kapali = Dugum { acilir: Some(0), ..d(50024, "a", 0, 0) };
        assert_eq!(eylemler(&kapali), [ElementAct::Expand]);
    }

    #[test]
    fn kimlik_karsilastirma() {
        let mut e = Element {
            no: 1,
            role: "button".into(),
            name: "Sil".into(),
            value: None,
            rect: P,
            enabled: true,
            focused: false,
            password: false,
            hwnd: 1,
            runtime_id: vec![1],
            acts: vec![],
        };
        assert!(ayni_oge(&e, &d(50000, "Sil", 500, 500)));
        assert!(!ayni_oge(&e, &d(50000, "Gonder", 0, 0)));
        assert!(!ayni_oge(&e, &d(50005, "Sil", 0, 0)));
        e.password = true;
        assert!(!ayni_oge(&e, &d(50000, "Sil", 0, 0)));
    }

    #[test]
    fn metin() {
        assert_eq!(ad_kirp("  a \n b\t"), "a b");
        assert_eq!(deger_kirp(&"ş".repeat(300)).chars().count(), 201);
        assert_eq!(deger_kirp("ş"), "ş");
        assert_eq!(ad_kirp(&"ab ".repeat(300)), ad_kirp(&"ab ".repeat(400)));
        assert!(ayni_metin("a\r\nb", "a\nb") && ayni_metin("a", "a\r\n") && !ayni_metin("a", "b"));
    }
}
