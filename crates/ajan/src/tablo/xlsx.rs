//! En kucuk gecerli .xlsx: hucre metni `inlineStr` oldugu icin hicbir zaman formul olmaz.
use super::sayi::Sayi;
use flate2::{write::DeflateEncoder, Compression, Crc};
use std::collections::HashSet;
use std::fmt::Write as _;
use std::io::Write as _;

/// Excel'in hucre siniri.
const HUCRE_SINIRI: usize = 32_000;

#[derive(Debug, Clone, PartialEq)]
pub enum Hucre {
    Metin(String),
    Sayi(Sayi),
    /// Bos ve sari boyali.
    Okunamadi,
}

pub struct Sayfa {
    pub ad: String,
    /// Bos ise baslik satiri yoktur.
    pub basliklar: Vec<Hucre>,
    pub satirlar: Vec<Vec<Hucre>>,
}

/// 0 -> A, 26 -> AA
pub fn sutun_adi(mut n: usize) -> String {
    let mut o = Vec::new();
    loop {
        o.push(b'A' + (n % 26) as u8);
        if n < 26 {
            break;
        }
        n = n / 26 - 1;
    }
    o.iter().rev().map(|b| *b as char).collect()
}

/// XML'de yeri olmayan karakterler atilir, "_x000D_" gibi yazilar Excel'ce cozulmesin diye korunur.
fn kacis(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for (i, c) in s.char_indices().take(HUCRE_SINIRI) {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\n' | '\t' => o.push(c),
            '\u{fffe}' | '\u{ffff}' => {}
            c if (c as u32) < 0x20 => {}
            '_' if xhhhh(&s.as_bytes()[i..]) => o.push_str("_x005F_"),
            c => o.push(c),
        }
    }
    o
}

fn xhhhh(b: &[u8]) -> bool {
    b.len() >= 7 && b[1] == b'x' && b[2..6].iter().all(u8::is_ascii_hexdigit) && b[6] == b'_'
}

/// Excel'in kabul ettigi, daha once kullanilmamis sayfa adi.
fn sayfa_adi(ad: &str, no: usize, kullanilan: &mut HashSet<String>) -> String {
    let temiz: String = ad.chars().map(|c| if c.is_control() || "[]:*?/\\".contains(c) { ' ' } else { c }).collect();
    let temiz = temiz.split_whitespace().collect::<Vec<_>>().join(" ");
    let temiz = temiz.trim_matches('\'').trim();
    let taban = if temiz.is_empty() || temiz.eq_ignore_ascii_case("history") { format!("Tablo {no}") } else { temiz.to_string() };
    let kirp = |n: usize| {
        let mut boy = 0;
        taban.chars().take_while(|c| { boy += c.len_utf16(); boy <= n }).collect::<String>().trim_end_matches(['\'', ' ']).to_string()
    };
    let mut aday = kirp(31);
    let mut i = 2;
    while !kullanilan.insert(aday.to_lowercase()) {
        aday = format!("{} ({i})", kirp(25));
        i += 1;
    }
    aday
}

/// Hucre bicimleri: 0 duz, 1 baslik, 2 okunamayan, sonra sayi bicimleri.
#[derive(Default)]
struct Bicimler(Vec<String>);

impl Bicimler {
    fn no(&mut self, b: &str) -> usize {
        3 + self.0.iter().position(|x| x == b).unwrap_or_else(|| {
            self.0.push(b.into());
            self.0.len() - 1
        })
    }

    fn xml(&self) -> String {
        let mut fmt = String::new();
        let mut xf = String::new();
        for (i, b) in self.0.iter().enumerate() {
            let _ = write!(fmt, r#"<numFmt numFmtId="{}" formatCode="{}"/>"#, 164 + i, kacis(b));
            let _ = write!(xf, r#"<xf numFmtId="{}" fontId="0" fillId="0" borderId="0" xfId="0" applyNumberFormat="1"/>"#, 164 + i);
        }
        let fmt = if fmt.is_empty() { fmt } else { format!(r#"<numFmts count="{}">{fmt}</numFmts>"#, self.0.len()) };
        format!(
            r#"{BAS}<styleSheet xmlns="{ANA}">{fmt}<fonts count="2"><font><sz val="11"/><name val="Calibri"/></font><font><b/><sz val="11"/><name val="Calibri"/></font></fonts><fills count="3"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill><fill><patternFill patternType="solid"><fgColor rgb="FFFFF2A8"/><bgColor indexed="64"/></patternFill></fill></fills><borders count="1"><border><left/><right/><top/><bottom/><diagonal/></border></borders><cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs><cellXfs count="{}"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/><xf numFmtId="0" fontId="1" fillId="0" borderId="0" xfId="0" applyFont="1"/><xf numFmtId="0" fontId="0" fillId="2" borderId="0" xfId="0" applyFill="1"/>{xf}</cellXfs><cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles></styleSheet>"#,
            3 + self.0.len()
        )
    }
}

const BAS: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";
const ANA: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const ILISKI: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const PAKET: &str = "http://schemas.openxmlformats.org/package/2006/relationships";

fn sayfa_xml(s: &Sayfa, b: &mut Bicimler) -> String {
    let satirlar: Vec<(&Vec<Hucre>, bool)> =
        (!s.basliklar.is_empty()).then_some((&s.basliklar, true)).into_iter().chain(s.satirlar.iter().map(|r| (r, false))).collect();
    let en = satirlar.iter().map(|(r, _)| r.len()).max().unwrap_or(0);
    let mut genislik = vec![8usize; en];
    let mut veri = String::new();
    for (i, (satir, baslik)) in satirlar.iter().enumerate() {
        let _ = write!(veri, r#"<row r="{}">"#, i + 1);
        for (j, h) in satir.iter().enumerate() {
            let yer = format!("{}{}", sutun_adi(j), i + 1);
            let boy = match h {
                Hucre::Metin(m) if m.is_empty() => 0,
                Hucre::Metin(m) => {
                    let bicim = if *baslik { r#" s="1""# } else { "" };
                    let _ = write!(veri, r#"<c r="{yer}"{bicim} t="inlineStr"><is><t xml:space="preserve">{}</t></is></c>"#, kacis(m));
                    m.lines().map(|l| l.chars().count()).max().unwrap_or(0) + *baslik as usize
                }
                Hucre::Sayi(n) => {
                    let _ = write!(veri, r#"<c r="{yer}" s="{}"><v>{}</v></c>"#, b.no(&n.bicim), n.yazi);
                    n.yazi.len() + n.yazi.len() / 3 + 3
                }
                Hucre::Okunamadi => {
                    let _ = write!(veri, r#"<c r="{yer}" s="2"/>"#);
                    0
                }
            };
            genislik[j] = genislik[j].max(boy + 2).min(60);
        }
        veri.push_str("</row>");
    }
    let sutunlar: String =
        genislik.iter().enumerate().map(|(i, g)| format!(r#"<col min="{0}" max="{0}" width="{g}" customWidth="1"/>"#, i + 1)).collect();
    let sutunlar = if sutunlar.is_empty() { sutunlar } else { format!("<cols>{sutunlar}</cols>") };
    // Uzun tabloda baslik satiri yerinde kalir.
    let gorunum = if s.basliklar.is_empty() {
        ""
    } else {
        r#"<sheetViews><sheetView workbookViewId="0"><pane ySplit="1" topLeftCell="A2" activePane="bottomLeft" state="frozen"/></sheetView></sheetViews>"#
    };
    format!(r#"{BAS}<worksheet xmlns="{ANA}">{gorunum}{sutunlar}<sheetData>{veri}</sheetData></worksheet>"#)
}

/// Calisma kitabinin baytlari ve sayfalara verilen adlar.
pub fn yaz(sayfalar: &[Sayfa]) -> Result<(Vec<u8>, Vec<String>), String> {
    if sayfalar.is_empty() {
        return Err("Yazılacak tablo yok.".into());
    }
    let mut b = Bicimler::default();
    let mut kullanilan = HashSet::new();
    let adlar: Vec<String> = sayfalar.iter().enumerate().map(|(i, s)| sayfa_adi(&s.ad, i + 1, &mut kullanilan)).collect();
    let mut dosyalar: Vec<(String, String)> =
        sayfalar.iter().enumerate().map(|(i, s)| (format!("xl/worksheets/sheet{}.xml", i + 1), sayfa_xml(s, &mut b))).collect();
    let (mut tur, mut liste, mut bag) = (String::new(), String::new(), String::new());
    for (i, ad) in adlar.iter().enumerate() {
        let n = i + 1;
        let _ = write!(tur, r#"<Override PartName="/xl/worksheets/sheet{n}.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>"#);
        let _ = write!(liste, r#"<sheet name="{}" sheetId="{n}" r:id="rId{n}"/>"#, kacis(ad));
        let _ = write!(bag, r#"<Relationship Id="rId{n}" Type="{ILISKI}/worksheet" Target="worksheets/sheet{n}.xml"/>"#);
    }
    let stil = adlar.len() + 1;
    let bas = [
        ("[Content_Types].xml", format!(r#"{BAS}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/>{tur}</Types>"#)),
        ("_rels/.rels", format!(r#"{BAS}<Relationships xmlns="{PAKET}"><Relationship Id="rId1" Type="{ILISKI}/officeDocument" Target="xl/workbook.xml"/></Relationships>"#)),
        ("xl/workbook.xml", format!(r#"{BAS}<workbook xmlns="{ANA}" xmlns:r="{ILISKI}"><sheets>{liste}</sheets></workbook>"#)),
        ("xl/_rels/workbook.xml.rels", format!(r#"{BAS}<Relationships xmlns="{PAKET}">{bag}<Relationship Id="rId{stil}" Type="{ILISKI}/styles" Target="styles.xml"/></Relationships>"#)),
        ("xl/styles.xml", b.xml()),
    ];
    dosyalar.splice(0..0, bas.map(|(a, v)| (a.to_string(), v)));
    zip(&dosyalar).map(|z| (z, adlar)).map_err(|e| format!("Excel dosyası hazırlanamadı: {e}"))
}

fn zip(dosyalar: &[(String, String)]) -> std::io::Result<Vec<u8>> {
    // 1 Ocak 1980: belirlenimci cikti.
    const TARIH: [u8; 4] = [0, 0, 0x21, 0];
    let (mut o, mut dizin) = (Vec::new(), Vec::new());
    for (ad, veri) in dosyalar {
        let mut crc = Crc::new();
        crc.update(veri.as_bytes());
        let mut e = DeflateEncoder::new(Vec::new(), Compression::default());
        e.write_all(veri.as_bytes())?;
        let sik = e.finish()?;
        let yer = o.len() as u32;
        // surum, bayrak, deflate, saat+tarih, crc, boylar, ad boyu, ek alan: iki baslikta ayni.
        let mut ortak = vec![20, 0, 0, 0, 8, 0];
        ortak.extend(TARIH);
        for n in [crc.sum(), sik.len() as u32, veri.len() as u32] {
            ortak.extend(n.to_le_bytes());
        }
        ortak.extend((ad.len() as u16).to_le_bytes());
        ortak.extend([0, 0]);
        o.extend(b"PK\x03\x04");
        o.extend(&ortak);
        o.extend(ad.as_bytes());
        o.extend(sik);
        dizin.extend(b"PK\x01\x02\x14\x00");
        dizin.extend(&ortak);
        dizin.extend([0; 10]);
        dizin.extend(yer.to_le_bytes());
        dizin.extend(ad.as_bytes());
    }
    let (yer, n) = (o.len() as u32, dosyalar.len() as u16);
    o.extend(&dizin);
    o.extend(b"PK\x05\x06\0\0\0\0");
    o.extend(n.to_le_bytes());
    o.extend(n.to_le_bytes());
    o.extend((dizin.len() as u32).to_le_bytes());
    o.extend(yer.to_le_bytes());
    o.extend([0, 0]);
    Ok(o)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use std::io::Read;

    /// Zip'i kendi dizininden acar, CRC'yi denetler.
    pub fn ac(z: &[u8]) -> Vec<(String, String)> {
        let u16_ = |i: usize| u16::from_le_bytes(z[i..i + 2].try_into().unwrap()) as usize;
        let u32_ = |i: usize| u32::from_le_bytes(z[i..i + 4].try_into().unwrap()) as usize;
        let son = z.len() - 22;
        assert_eq!(&z[son..son + 4], b"PK\x05\x06");
        let mut d = u32_(son + 16);
        assert_eq!(d + u32_(son + 12), son);
        (0..u16_(son + 10)).map(|_| {
            assert_eq!(&z[d..d + 4], b"PK\x01\x02");
            let (crc, sik, boy, adb, yer) = (u32_(d + 16), u32_(d + 20), u32_(d + 24), u16_(d + 28), u32_(d + 42));
            let ad = String::from_utf8(z[d + 46..d + 46 + adb].to_vec()).unwrap();
            d += 46 + adb;
            assert_eq!(&z[yer..yer + 4], b"PK\x03\x04");
            let bas = yer + 30 + u16_(yer + 26) + u16_(yer + 28);
            let mut v = String::new();
            flate2::read::DeflateDecoder::new(&z[bas..bas + sik]).read_to_string(&mut v).unwrap();
            assert_eq!(v.len(), boy);
            let mut c = Crc::new();
            c.update(v.as_bytes());
            assert_eq!(c.sum() as usize, crc);
            (ad, v)
        }).collect()
    }

    fn m(s: &str) -> Hucre {
        Hucre::Metin(s.into())
    }

    #[test]
    fn sutun_adlari() {
        for (n, a) in [(0, "A"), (25, "Z"), (26, "AA"), (51, "AZ"), (52, "BA"), (701, "ZZ"), (702, "AAA")] {
            assert_eq!(sutun_adi(n), a);
        }
    }

    #[test]
    fn metin_formul_olmaz_ve_kacis_yapilir() {
        let s = Sayfa {
            ad: "A/B: <x>".into(),
            basliklar: vec![m("Ad & \"soyad\""), m("Tutar")],
            satirlar: vec![
                vec![m("=HYPERLINK(\"http://x\")"), Hucre::Sayi(Sayi { yazi: "1234.50".into(), bicim: "#,##0.00\" ₺\"".into() })],
                vec![m("a\u{0}\u{b}b<c>_x000D_\u{ffff}"), Hucre::Okunamadi],
            ],
        };
        let iki = Sayfa { ad: "a b  <X>".into(), basliklar: vec![], satirlar: vec![vec![m("1")]] };
        let (z, adlar) = yaz(&[s, iki]).unwrap();
        assert_eq!(adlar, ["A B <x>", "a b <X> (2)"]);
        let d = ac(&z);
        let al = |a: &str| &d.iter().find(|x| x.0 == a).unwrap().1;
        let s1 = al("xl/worksheets/sheet1.xml");
        assert!(!s1.contains("<f>"));
        assert!(s1.contains(r#"t="inlineStr"><is><t xml:space="preserve">=HYPERLINK(&quot;http://x&quot;)</t>"#), "{s1}");
        assert!(s1.contains("ab&lt;c&gt;_x005F_x000D_</t>"), "{s1}");
        assert!(s1.contains(r#"<c r="B2" s="3"><v>1234.50</v></c>"#));
        assert!(s1.contains(r#"<c r="B3" s="2"/>"#));
        assert!(al("xl/styles.xml").contains(r##"formatCode="#,##0.00&quot; ₺&quot;""##));
        assert!(al("xl/workbook.xml").contains(r#"name="A B &lt;x&gt;""#));
    }

    #[test]
    fn sayfa_adlari_gecerli_ve_benzersiz() {
        let mut k = HashSet::new();
        assert_eq!(sayfa_adi("  '[]' ", 3, &mut k), "Tablo 3");
        let uzun = "ş".repeat(40);
        assert_eq!(sayfa_adi(&uzun, 1, &mut k).chars().count(), 31);
        assert!(sayfa_adi(&uzun, 2, &mut k).ends_with(" (2)"));
        assert_eq!(sayfa_adi("Fatura", 1, &mut k), "Fatura");
        assert_eq!(sayfa_adi("FATURA", 1, &mut k), "FATURA (2)");
    }
}
