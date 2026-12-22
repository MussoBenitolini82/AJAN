//! Tablodaki yazinin sayi mi metin mi oldugu. Turkce (1.234,56) ve Ingilizce (1,234.56) yazim
//! belgenin kendi kesin sayilarindan anlasilir; belirsiz kalan hucre metin olarak birakilir.
use guvenlik::fold;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ondalik {
    Virgul,
    Nokta,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Sayi {
    /// Dosyaya yazilan tam deger: "-1234.56"
    pub yazi: String,
    /// Excel sayi bicimi: `#,##0.00" ₺"`
    pub bicim: String,
}

impl Sayi {
    pub fn deger(&self) -> f64 {
        self.yazi.parse().unwrap_or(0.0)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Okunus {
    Sayi(Sayi),
    Metin,
    /// "1.234": binlik mi ondalik mi, belgeden anlasilmiyor; cagiran kullaniciya bildirir.
    Belirsiz,
}

/// Basligin sutun hakkinda soyledigi.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ipucu {
    Yok,
    /// Tarih, saat, telefon, IBAN: hep metin.
    Metin,
    /// Kod ve numara: yalniz kisa duz sayi sayidir.
    Kod,
}

const METIN_SOZ: [&str; 12] = ["telefon", "telefonu", "tel", "gsm", "faks", "fax", "phone", "iban", "saat", "saati", "time", "date"];
const KOD_SOZ: [&str; 32] = [
    "no", "nosu", "numara", "numarasi", "kod", "kodu", "code", "barkod", "barkodu", "barcode", "seri", "tc", "tckn", "vkn", "posta", "plaka",
    "id", "sku", "hesap", "madde", "sira", "poz", "pozisyon", "bolum", "surum", "versiyon", "version", "revizyon", "rev", "ref", "referans", "item",
];
const PARA_SOZ: [&str; 14] =
    ["tutar", "fiyat", "ucret", "bedel", "gider", "masraf", "toplam", "fatura", "odeme", "borc", "alacak", "price", "amount", "total"];

fn sozler(s: &str) -> Vec<String> {
    fold(s).split(|c: char| !c.is_alphanumeric()).filter(|x| !x.is_empty()).map(Into::into).collect()
}

fn soz_ipucu(s: &str) -> Ipucu {
    if METIN_SOZ.contains(&s) || s.starts_with("tarih") {
        Ipucu::Metin
    } else if KOD_SOZ.contains(&s) {
        Ipucu::Kod
    } else {
        Ipucu::Yok
    }
}

/// Son soz belirler: "Fatura No" koddur, "Telefon faturası" ve "Hesap ücreti" paradir.
pub fn ipucu(baslik: &str) -> Ipucu {
    let s = sozler(baslik);
    match s.last().map_or(Ipucu::Yok, |x| soz_ipucu(x)) {
        Ipucu::Yok if !para_basligi(baslik) => s.iter().map(|x| soz_ipucu(x)).find(|i| *i != Ipucu::Yok).unwrap_or(Ipucu::Yok),
        i => i,
    }
}

/// Ipucu etiketin son sozunden mi geliyor ("Vergi No"), yoksa icinden mi ("Telefon kullanımı")?
pub fn son_soz_ipucu(etiket: &str) -> bool {
    sozler(etiket).last().is_some_and(|x| soz_ipucu(x) != Ipucu::Yok)
}

pub fn para_basligi(baslik: &str) -> bool {
    sozler(baslik).iter().any(|x| PARA_SOZ.iter().any(|p| x.starts_with(p)))
}

/// Kod sutununda bile sayi olan yazim: para ya da yuzde isareti, iki ayracin birlikte kullanimi.
fn acik(p: &Parca) -> bool {
    p.yuzde || !p.on.is_empty() || !p.son.is_empty() || p.govde.contains('.') && p.govde.contains(',')
}

/// "90,50": virgullu kesir; tarih, saat ve poz numarasi boyle yazilmaz.
pub fn acik_tutar(s: &str) -> bool {
    parcala(s).is_some_and(|p| {
        let y = yazilis(&p.govde);
        y != Yazilis::Degil && (acik(&p) || y == Yazilis::Zayif(Ondalik::Virgul))
    })
}

const PARA: [&str; 9] = ["₺", "$", "€", "£", "TL", "TRY", "USD", "EUR", "GBP"];

struct Parca {
    eksi: bool,
    yuzde: bool,
    on: String,
    son: String,
    govde: String,
}

fn parcala(s: &str) -> Option<Parca> {
    let duz = s.replace(['\u{a0}', '\u{202f}'], " ").replace(['−', '–'], "-");
    let mut t = duz.trim();
    let mut p = Parca { eksi: false, yuzde: false, on: String::new(), son: String::new(), govde: String::new() };
    // Muhasebe eksisi; "(5)" gibi dipnotlar sayilmaz.
    if let Some(ic) = t.strip_prefix('(').and_then(|x| x.strip_suffix(')')) {
        if !ic.contains(['.', ',']) {
            return None;
        }
        p.eksi = true;
        t = ic.trim();
    }
    let eksi_al = |t: &mut &str, p: &mut Parca| {
        if let Some(k) = t.strip_prefix('-').filter(|_| !p.eksi) {
            p.eksi = true;
            *t = k;
        }
    };
    eksi_al(&mut t, &mut p);
    if let Some(k) = t.strip_prefix('%') {
        p.yuzde = true;
        t = k.trim_start();
    } else if let Some(k) = t.strip_suffix('%') {
        p.yuzde = true;
        t = k.trim_end();
    } else if let Some((b, k)) = PARA.iter().find_map(|b| t.strip_prefix(b).map(|k| (b, k))) {
        p.on = format!("{b}{}", if k.starts_with(' ') { " " } else { "" });
        t = k.trim_start();
    } else if let Some((b, k)) = PARA.iter().find_map(|b| t.strip_suffix(b).map(|k| (b, k))) {
        p.son = format!("{}{b}", if k.ends_with(' ') { " " } else { "" });
        t = k.trim_end();
    }
    eksi_al(&mut t, &mut p);
    if t.is_empty() || !t.starts_with(|c: char| c.is_ascii_digit()) || !t.chars().all(|c| c.is_ascii_digit() || matches!(c, '.' | ',')) {
        return None;
    }
    p.govde = t.into();
    Some(p)
}

/// Govdenin yazilisi; (tam kisim, kesir, binlik ayracli mi)
#[derive(Clone, Copy, PartialEq)]
enum Yazilis {
    Duz,
    Kesin(Ondalik),
    Zayif(Ondalik),
    Belirsiz,
    Degil,
}

/// "1.234.567" gibi: ilk oba 1-3, sonrakiler tam 3 hane.
fn binlik(s: &str, ayrac: char) -> bool {
    let mut o = s.split(ayrac);
    let ilk = o.next().unwrap_or_default();
    (1..=3).contains(&ilk.len()) && !ilk.starts_with('0') && ilk.bytes().all(|b| b.is_ascii_digit()) && o.all(|x| x.len() == 3 && x.bytes().all(|b| b.is_ascii_digit()))
}

fn yazilis(g: &str) -> Yazilis {
    let (v, n) = (g.matches(',').count(), g.matches('.').count());
    if v == 0 && n == 0 {
        return Yazilis::Duz;
    }
    let son = if g.rfind(',') > g.rfind('.') { ',' } else { '.' };
    let tur = |c| if c == ',' { Ondalik::Virgul } else { Ondalik::Nokta };
    let oteki = if son == ',' { '.' } else { ',' };
    if v > 0 && n > 0 {
        let (tam, kesir) = g.rsplit_once(son).unwrap_or_default();
        return if !tam.contains(son) && binlik(tam, oteki) && !kesir.is_empty() { Yazilis::Kesin(tur(son)) } else { Yazilis::Degil };
    }
    if v + n > 1 {
        return if binlik(g, son) { Yazilis::Kesin(tur(oteki)) } else { Yazilis::Degil };
    }
    let (tam, kesir) = g.split_once(son).unwrap_or_default();
    if tam.is_empty() || kesir.is_empty() || tam.len() > 1 && tam.starts_with('0') {
        Yazilis::Degil
    } else if kesir.len() == 3 && tam.len() <= 3 && tam != "0" {
        Yazilis::Belirsiz
    } else {
        Yazilis::Zayif(tur(son))
    }
}

/// Belgenin ondalik ayraci. "1.250" sayisinin 1250 mi 1,25 mi oldugu buna baglidir; o yuzden yalniz
/// suphesiz yazimlar kanittir: iki ayracli sayi, para/yuzde isaretli kesir, para sutunundaki iki haneli
/// kesir. Kod ve tarih sutunlari ile yalin "1.1", "14.30" sayilmaz. Celiskide None.
/// Girdi: (hucre, ipucu, sutun para mi)
pub fn ondalik_bul<'a>(hucreler: impl Iterator<Item = (&'a str, Ipucu, bool)>) -> Option<Ondalik> {
    let mut var = [false; 2];
    for (h, i, para) in hucreler {
        let Some(p) = parcala(h).filter(|p| i == Ipucu::Yok || acik(p)) else { continue };
        match yazilis(&p.govde) {
            Yazilis::Kesin(o) => var[o as usize] = true,
            Yazilis::Zayif(o) if acik(&p) || para && p.govde.rsplit([',', '.']).next().is_some_and(|k| k.len() == 2) => var[o as usize] = true,
            _ => {}
        }
    }
    match var {
        [true, false] => Some(Ondalik::Virgul),
        [false, true] => Some(Ondalik::Nokta),
        _ => None,
    }
}

pub fn oku(s: &str, belge: Option<Ondalik>, ipucu: Ipucu) -> Okunus {
    use Yazilis::*;
    let Some(p) = parcala(s) else { return Okunus::Metin };
    let ipucu = if acik(&p) { Ipucu::Yok } else { ipucu };
    if ipucu == Ipucu::Metin {
        return Okunus::Metin;
    }
    let y = yazilis(&p.govde);
    let ondalik = match (&y, belge) {
        (Degil, _) => return Okunus::Metin,
        (Duz, _) => Ondalik::Nokta,
        (Kesin(o), _) => *o,
        (Zayif(_), _) if ipucu == Ipucu::Kod => return Okunus::Metin,
        // Belgenin geri kalanina uymuyor: tarih, saat ya da yanlis okunmus ayrac.
        (Zayif(o), Some(b)) if *o != b => return Okunus::Belirsiz,
        (Zayif(o), _) => *o,
        (Belirsiz, _) if ipucu == Ipucu::Kod => return Okunus::Metin,
        (Belirsiz, Some(b)) => b,
        (Belirsiz, None) => return Okunus::Belirsiz,
    };
    let (on, bin) = if ondalik == Ondalik::Virgul { (',', '.') } else { ('.', ',') };
    let (tam, kesir) = p.govde.split_once(on).unwrap_or((&p.govde, ""));
    let gruplu = tam.contains(bin);
    let tam: String = tam.chars().filter(char::is_ascii_digit).collect();
    // Kod, telefon, kimlik ve 15 haneden uzunlar: Excel sayiya cevirirse hane kaybolur.
    if tam.len() > 1 && tam.starts_with('0') || tam.len() + kesir.len() > 15 || y == Duz && tam.len() >= 10 {
        return Okunus::Metin;
    }
    if ipucu == Ipucu::Kod && (y != Duz || tam.len() > 4) {
        return Okunus::Metin;
    }
    let (mut t, mut k) = (tam, kesir.to_string());
    let mut bicim = String::from(if gruplu { "#,##0" } else { "0" });
    if !kesir.is_empty() {
        bicim = format!("{bicim}.{}", "0".repeat(kesir.len()));
    }
    if p.yuzde {
        t = format!("{t:0>3}");
        k = format!("{}{k}", t.split_off(t.len() - 2));
        t = match t.trim_start_matches('0') {
            "" => "0".into(),
            x => x.into(),
        };
        bicim.push('%');
    }
    if !p.on.is_empty() {
        bicim = format!("\"{}\"{bicim}", p.on);
    }
    if !p.son.is_empty() {
        bicim = format!("{bicim}\"{}\"", p.son);
    }
    let yazi = format!("{}{t}{}{k}", if p.eksi { "-" } else { "" }, if k.is_empty() { "" } else { "." });
    Okunus::Sayi(Sayi { yazi, bicim })
}

#[cfg(test)]
mod tests {
    use super::*;
    use Ondalik::*;

    fn s(m: &str, b: Option<Ondalik>) -> Option<(String, String)> {
        match oku(m, b, Ipucu::Yok) {
            Okunus::Sayi(s) => Some((s.yazi, s.bicim)),
            _ => None,
        }
    }

    #[test]
    fn turkce_ve_ingilizce_sayi_ayrilir() {
        for (m, y, b) in [
            ("1.234,56", "1234.56", "#,##0.00"),
            ("1,234.56", "1234.56", "#,##0.00"),
            ("12,5", "12.5", "0.0"),
            ("1.234.567", "1234567", "#,##0"),
            ("42", "42", "0"),
            ("0", "0", "0"),
            ("0,125", "0.125", "0.000"),
            ("-5", "-5", "0"),
            ("−1.250,00 TL", "-1250.00", "#,##0.00\" TL\""),
            ("₺1.234,50", "1234.50", "\"₺\"#,##0.00"),
            ("$ 1,234.50", "1234.50", "\"$ \"#,##0.00"),
            ("(1.234,00)", "-1234.00", "#,##0.00"),
            ("%18", "0.18", "0%"),
            ("%5", "0.05", "0%"),
            ("12,5%", "0.125", "0.0%"),
            ("%100", "1.00", "0%"),
        ] {
            assert_eq!(s(m, None), Some((y.into(), b.into())), "{m}");
        }
    }

    #[test]
    fn belirsiz_sayi_belgeye_gore_okunur() {
        assert_eq!(oku("1.234", None, Ipucu::Yok), Okunus::Belirsiz);
        assert_eq!(s("1.234", Some(Virgul)).unwrap().0, "1234");
        assert_eq!(s("1.234", Some(Nokta)).unwrap().0, "1.234");
        assert_eq!(s("1,234", Some(Nokta)).unwrap().0, "1234");
        // Turkce belgede "12.03" tarih ya da saattir.
        assert_eq!(s("12.03", Some(Virgul)), None);
        let b = |l: &[&str]| ondalik_bul(l.iter().map(|x| (*x, Ipucu::Yok, false)));
        assert_eq!(b(&["1.234", "12,50 TL", "a"]), Some(Virgul));
        assert_eq!(b(&["1.234,00", "12.50"]), Some(Virgul));
        assert_eq!(b(&["1,234", "$12.50"]), Some(Nokta));
        assert_eq!(b(&["12,50 TL", "$12.50"]), None);
        // Yalin zayif yazim bin katlik karara yetmez; para sutununda iki haneli kesir yeter.
        for z in [["1.1", "1.2"], ["14.30", "09.15"], ["12,5", "3,5"], ["1.234", "7"]] {
            assert_eq!(b(&z), None, "{z:?}");
        }
        assert_eq!(ondalik_bul([("12,50", Ipucu::Yok, true)].into_iter()), Some(Virgul));
        assert_eq!(ondalik_bul([("12.5", Ipucu::Yok, true)].into_iter()), None);
        for i in [Ipucu::Kod, Ipucu::Metin] {
            assert_eq!(ondalik_bul([("1.10", i, true), ("1.234.567", i, false)].into_iter()), None);
        }
    }

    #[test]
    fn kod_telefon_tarih_metin_kalir() {
        for m in [
            "007", "0532 123 45 67", "05321234567", "5321234567", "+905321234567", "TR330006100519786457841326", "1234567890123456",
            "12345678901", "12.03.2024", "14:30", "1.2.3", "192.168.1.1", "00,5", "5-", "(5)", "", "-", "1 234", "12/03", "3 adet", "=1+1",
            "1.234.56", "1,23,456", ".5", "5.", "1e5", "٣", "123.456.789.012.345.678",
        ] {
            assert!(!matches!(oku(m, None, Ipucu::Yok), Okunus::Sayi(_)), "{m}");
        }
        assert_eq!(ipucu("Fatura No"), Ipucu::Kod);
        assert_eq!(ipucu("Ürün Kodu"), Ipucu::Kod);
        assert_eq!(ipucu("İşlem Tarihi"), Ipucu::Metin);
        assert_eq!(ipucu("Cep Telefonu"), Ipucu::Metin);
        for k in ["Poz No", "Poz", "Madde", "Sıra", "Sıra No", "Hesap", "Posta Kodu"] {
            assert_eq!(ipucu(k), Ipucu::Kod, "{k}");
        }
        for k in ["Telefon faturası", "Posta gideri", "Hesap ücreti", "Saat Ücreti", "Toplam Tutar", "Notlar"] {
            assert_eq!(ipucu(k), Ipucu::Yok, "{k}");
        }
        assert_eq!(ipucu("Fatura Tarihi"), Ipucu::Metin);
        assert_eq!(oku("1.10", None, Ipucu::Kod), Okunus::Metin);
        assert!(matches!(oku("1.250,00", None, Ipucu::Kod), Okunus::Sayi(_)));
        assert!(matches!(oku("45 TL", None, Ipucu::Metin), Okunus::Sayi(_)));
        assert_eq!(ipucu("Birim Fiyat"), Ipucu::Yok);
        assert_eq!(oku("34000", None, Ipucu::Kod), Okunus::Metin);
        assert!(matches!(oku("3", None, Ipucu::Kod), Okunus::Sayi(_)));
        assert_eq!(oku("12.50", None, Ipucu::Metin), Okunus::Metin);
    }
}
