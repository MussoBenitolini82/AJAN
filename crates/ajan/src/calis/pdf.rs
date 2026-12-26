//! Kucuk PDF metin okuyucu: nesneleri xref'e guvenmeden tarar, sayfa icerigini calistirir ve
//! glif kodlarini ToUnicode / Encoding / ActualText ile harfe cevirir. Goruntu ve sifre cozmez.
use flate2::read::ZlibDecoder;
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::rc::Rc;

type Sozluk = HashMap<String, Nesne>;
type Matris = [f64; 6];

const BIRIM: Matris = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
const EN_BUYUK_AKIS: u64 = 32 * 1024 * 1024;
/// Bir belgede acilan akislarin toplami: kucuk bir dosya ayni akisi binlerce kez actirabilir.
const EN_COK_ACILAN: usize = if cfg!(test) { 8 << 20 } else { 256 << 20 };
const EN_COK_ISLEC: usize = 5_000_000;
const EN_COK_ESLEME: usize = 200_000;
const EN_COK_DERINLIK: u32 = 40;
const BILINMEYEN: char = '\u{FFFD}';

#[derive(Debug, Clone)]
enum Nesne {
    Bos,
    Sayi(f64),
    Ad(String),
    Dizgi(Vec<u8>),
    Dizi(Vec<Nesne>),
    Sozluk(Sozluk),
    Ref(u32),
    Islec(Vec<u8>),
}

impl Nesne {
    fn sayi(&self) -> Option<f64> {
        if let Nesne::Sayi(s) = self { Some(*s) } else { None }
    }
    fn ad(&self) -> Option<&str> {
        if let Nesne::Ad(s) = self { Some(s) } else { None }
    }
    fn sozluk(&self) -> Option<&Sozluk> {
        if let Nesne::Sozluk(s) = self { Some(s) } else { None }
    }
}

fn bosluk(b: u8) -> bool {
    matches!(b, 0 | 9 | 10 | 12 | 13 | 32)
}

fn ayirici(b: u8) -> bool {
    matches!(b, b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%')
}

fn bul(b: &[u8], aranan: &[u8], bas: usize) -> Option<usize> {
    b.get(bas..)?.windows(aranan.len()).position(|w| w == aranan).map(|p| p + bas)
}

struct Okuyucu<'a> {
    b: &'a [u8],
    i: usize,
}

impl Okuyucu<'_> {
    fn bak(&self) -> Option<u8> {
        self.b.get(self.i).copied()
    }

    fn bosluk_atla(&mut self) {
        while let Some(c) = self.bak() {
            if c == b'%' {
                while self.bak().is_some_and(|c| c != b'\n' && c != b'\r') {
                    self.i += 1;
                }
            } else if bosluk(c) {
                self.i += 1;
            } else {
                break;
            }
        }
    }

    fn duz(&mut self) -> &[u8] {
        let bas = self.i;
        while self.bak().is_some_and(|c| !bosluk(c) && !ayirici(c)) {
            self.i += 1;
        }
        &self.b[bas..self.i]
    }

    fn sonraki(&mut self, derinlik: u32) -> Option<Nesne> {
        self.bosluk_atla();
        let c = self.bak()?;
        if derinlik > EN_COK_DERINLIK {
            self.i = self.b.len();
            return None;
        }
        Some(match c {
            b'/' => {
                self.i += 1;
                Nesne::Ad(ad_coz(self.duz()))
            }
            b'(' => Nesne::Dizgi(self.dizgi()),
            b'<' if self.b.get(self.i + 1) == Some(&b'<') => {
                self.i += 2;
                let mut s = Sozluk::new();
                loop {
                    self.bosluk_atla();
                    match self.bak() {
                        None => break,
                        Some(b'>') => {
                            self.i = (self.i + 2).min(self.b.len());
                            break;
                        }
                        _ => {}
                    }
                    let Some(Nesne::Ad(ad)) = self.sonraki(derinlik + 1) else { continue };
                    self.bosluk_atla();
                    if self.bak() != Some(b'>') {
                        s.insert(ad, self.sonraki(derinlik + 1)?);
                    } else if self.b.get(self.i + 1) != Some(&b'>') {
                        self.i += 1;
                    }
                }
                Nesne::Sozluk(s)
            }
            b'<' => {
                self.i += 1;
                let bas = self.i;
                while self.bak().is_some_and(|c| c != b'>') {
                    self.i += 1;
                }
                let h = onaltilik(&self.b[bas..self.i]);
                self.i = (self.i + 1).min(self.b.len());
                Nesne::Dizgi(h)
            }
            b'[' => {
                self.i += 1;
                let mut d = Vec::new();
                loop {
                    self.bosluk_atla();
                    match self.bak() {
                        None => break,
                        Some(b']') => {
                            self.i += 1;
                            break;
                        }
                        _ => d.push(self.sonraki(derinlik + 1)?),
                    }
                }
                Nesne::Dizi(d)
            }
            b'0'..=b'9' | b'+' | b'-' | b'.' => {
                let s = String::from_utf8_lossy(self.duz()).into_owned();
                if s.bytes().all(|c| c.is_ascii_digit()) {
                    if let Some(son) = self.ref_mi() {
                        self.i = son;
                        return Some(s.parse().map_or(Nesne::Bos, Nesne::Ref));
                    }
                }
                Nesne::Sayi(s.parse().unwrap_or(0.0))
            }
            b')' | b'>' | b']' | b'{' | b'}' => {
                self.i += 1;
                Nesne::Islec(vec![c])
            }
            _ => Nesne::Islec(self.duz().to_vec()),
        })
    }

    /// Sayidan sonra "0 R" geliyorsa bittigi yer.
    fn ref_mi(&self) -> Option<usize> {
        let b = self.b;
        let mut i = self.i;
        let atla = |i: &mut usize, f: fn(u8) -> bool| {
            let bas = *i;
            while b.get(*i).is_some_and(|c| f(*c)) {
                *i += 1;
            }
            *i > bas
        };
        let uygun = atla(&mut i, bosluk) && atla(&mut i, |c| c.is_ascii_digit()) && atla(&mut i, bosluk);
        (uygun && b.get(i) == Some(&b'R') && b.get(i + 1).is_none_or(|c| bosluk(*c) || ayirici(*c))).then_some(i + 1)
    }

    fn dizgi(&mut self) -> Vec<u8> {
        let mut v = Vec::new();
        let mut derin = 1;
        self.i += 1;
        while let Some(c) = self.bak() {
            self.i += 1;
            match c {
                b'(' => derin += 1,
                b')' => {
                    derin -= 1;
                    if derin == 0 {
                        break;
                    }
                }
                b'\\' => {
                    let Some(n) = self.bak() else { break };
                    self.i += 1;
                    match n {
                        b'n' => v.push(b'\n'),
                        b'r' => v.push(b'\r'),
                        b't' => v.push(b'\t'),
                        b'b' => v.push(8),
                        b'f' => v.push(12),
                        b'0'..=b'7' => {
                            let mut s = u32::from(n - b'0');
                            for _ in 0..2 {
                                match self.bak() {
                                    Some(r @ b'0'..=b'7') => {
                                        s = s * 8 + u32::from(r - b'0');
                                        self.i += 1;
                                    }
                                    _ => break,
                                }
                            }
                            v.push(s as u8);
                        }
                        b'\r' => {
                            if self.bak() == Some(b'\n') {
                                self.i += 1;
                            }
                        }
                        b'\n' => {}
                        _ => v.push(n),
                    }
                    continue;
                }
                _ => {}
            }
            v.push(c);
        }
        v
    }
}

fn ad_coz(b: &[u8]) -> String {
    let mut v = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let kod = (b[i] == b'#')
            .then(|| b.get(i + 1..i + 3).and_then(|h| std::str::from_utf8(h).ok()))
            .flatten()
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        v.push(kod.unwrap_or(b[i]));
        i += if kod.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&v).into_owned()
}

fn onaltilik(b: &[u8]) -> Vec<u8> {
    let mut h: Vec<u8> = b.iter().filter_map(|c| (*c as char).to_digit(16)).map(|d| d as u8).collect();
    if h.len() % 2 == 1 {
        h.push(0);
    }
    h.chunks(2).map(|c| c[0] << 4 | c[1]).collect()
}

fn ascii85(b: &[u8]) -> Vec<u8> {
    let mut cikti = Vec::new();
    let mut grup: Vec<u32> = Vec::with_capacity(5);
    let mut yaz = |g: &[u32]| {
        let n = g.len();
        let deger = (0..5).fold(0u32, |a, i| a.wrapping_mul(85).wrapping_add(g.get(i).copied().unwrap_or(84)));
        cikti.extend_from_slice(&deger.to_be_bytes()[..n - 1]);
    };
    for &c in b {
        match c {
            b'~' => break,
            b'z' if grup.is_empty() => yaz(&[0; 5]),
            b'!'..=b'u' => {
                grup.push(u32::from(c - b'!'));
                if grup.len() == 5 {
                    yaz(&grup);
                    grup.clear();
                }
            }
            _ => {}
        }
    }
    if grup.len() > 1 {
        yaz(&grup);
    }
    cikti
}

fn zlib_ac(b: &[u8]) -> Vec<u8> {
    let mut v = Vec::new();
    // Sonu bozuk akista o ana kadar acilan kalir.
    let _ = ZlibDecoder::new(b).take(EN_BUYUK_AKIS).read_to_end(&mut v);
    v
}

#[derive(Default)]
struct Belge<'a> {
    nesneler: HashMap<u32, (Nesne, Option<&'a [u8]>)>,
    kok: Option<Nesne>,
    sifreli: bool,
    acilan: std::cell::Cell<usize>,
}

impl<'a> Belge<'a> {
    fn oku(b: &'a [u8]) -> Self {
        let mut belge = Belge::default();
        let mut i = 0;
        while let Some(p) = bul(b, b"obj", i) {
            i = p + 3;
            let Some(no) = nesne_no(&b[..p]) else { continue };
            let mut o = Okuyucu { b, i };
            let Some(n) = o.sonraki(0) else { continue };
            o.bosluk_atla();
            let mut akis = None;
            if let Some(s) = n.sozluk().filter(|_| b[o.i..].starts_with(b"stream")) {
                let mut bas = o.i + 6;
                if b.get(bas) == Some(&b'\r') {
                    bas += 1;
                }
                if b.get(bas) == Some(&b'\n') {
                    bas += 1;
                }
                let boy = s.get("Length").and_then(Nesne::sayi).map(|l| bas.saturating_add(l as usize)).filter(|&e| {
                    let mut o = Okuyucu { b, i: e };
                    o.bosluk_atla();
                    b.get(o.i..).is_some_and(|k| k.starts_with(b"endstream"))
                });
                let bit = boy.or_else(|| bul(b, b"endstream", bas)).unwrap_or(b.len());
                i = bit;
                akis = Some(&b[bas.min(bit)..bit]);
                match s.get("Type").and_then(Nesne::ad) {
                    Some("XRef") => belge.kuyruk(s),
                    Some("ObjStm") => belge.akis_nesneleri(s, akis.unwrap_or_default()),
                    _ => {}
                }
            }
            belge.nesneler.insert(no, (n, akis));
        }
        let mut i = 0;
        while let Some(p) = bul(b, b"trailer", i) {
            i = p + 7;
            if let Some(Nesne::Sozluk(s)) = (Okuyucu { b, i }).sonraki(0) {
                belge.kuyruk(&s);
            }
        }
        belge
    }

    fn kuyruk(&mut self, s: &Sozluk) {
        self.sifreli |= s.contains_key("Encrypt");
        if let Some(k) = s.get("Root") {
            self.kok = Some(k.clone());
        }
    }

    fn akis_nesneleri(&mut self, s: &Sozluk, ham: &[u8]) {
        let Some(veri) = self.akis_ac(s, ham) else { return };
        let ilk = s.get("First").and_then(Nesne::sayi).unwrap_or(0.0) as usize;
        let mut o = Okuyucu { b: &veri, i: 0 };
        loop {
            // Basliktan sonraki bosluk da `ilk`ten once sayilir: govdenin sayilari baslik sanilmasin.
            o.bosluk_atla();
            if o.i >= ilk {
                break;
            }
            let (Some(Nesne::Sayi(no)), Some(Nesne::Sayi(yer))) = (o.sonraki(0), o.sonraki(0)) else { break };
            let yer = ilk.saturating_add(yer as usize);
            if let Some(n) = (Okuyucu { b: &veri, i: yer.min(veri.len()) }).sonraki(0) {
                self.nesneler.insert(no as u32, (n, None));
            }
        }
    }

    fn coz<'b>(&'b self, mut n: &'b Nesne) -> &'b Nesne {
        for _ in 0..16 {
            let Nesne::Ref(r) = n else { return n };
            n = self.nesneler.get(r).map_or(&Nesne::Bos, |(n, _)| n);
        }
        &Nesne::Bos
    }

    fn al<'b>(&'b self, s: &'b Sozluk, ad: &str) -> &'b Nesne {
        s.get(ad).map_or(&Nesne::Bos, |n| self.coz(n))
    }

    fn akis_ac(&self, s: &Sozluk, ham: &[u8]) -> Option<Vec<u8>> {
        let tek;
        let suzgecler = match self.al(s, "Filter") {
            Nesne::Dizi(d) => d.as_slice(),
            Nesne::Bos => &[],
            n => {
                tek = [n.clone()];
                &tek
            }
        };
        if suzgecler.len() > 8 || self.acilan.get() >= EN_COK_ACILAN {
            return None;
        }
        let mut v = ham.to_vec();
        for f in suzgecler {
            v = match self.coz(f).ad()? {
                "FlateDecode" | "Fl" => zlib_ac(&v),
                "ASCII85Decode" | "A85" => ascii85(&v),
                "ASCIIHexDecode" | "AHx" => onaltilik(&v),
                _ => return None,
            };
            self.acilan.set(self.acilan.get().saturating_add(v.len()));
        }
        self.acilan.set(self.acilan.get().saturating_add(ham.len()));
        Some(v)
    }

    fn akis(&self, n: &Nesne) -> Option<Vec<u8>> {
        let Nesne::Ref(r) = n else { return None };
        match self.nesneler.get(r)? {
            (Nesne::Sozluk(s), Some(ham)) => self.akis_ac(s, ham),
            (n @ Nesne::Ref(_), _) => self.akis(self.coz_ref(n)),
            _ => None,
        }
    }

    /// Ref zincirinin son Ref'i (akisi olan nesne).
    fn coz_ref<'b>(&'b self, mut n: &'b Nesne) -> &'b Nesne {
        for _ in 0..16 {
            match n {
                Nesne::Ref(r) => match self.nesneler.get(r) {
                    Some((i @ Nesne::Ref(_), _)) => n = i,
                    Some(_) => return n,
                    None => return &Nesne::Bos,
                },
                _ => return n,
            }
        }
        &Nesne::Bos
    }

    /// Sayfalar sirayla; Resources ust dugumden miras kalir.
    fn sayfalar(&self) -> Vec<(&Sozluk, &Sozluk)> {
        let kok = self.kok.as_ref().and_then(|k| self.coz(k).sozluk()).filter(|s| s.contains_key("Pages")).or_else(|| {
            self.nesneler.values().filter_map(|(n, _)| n.sozluk()).find(|s| self.al(s, "Type").ad() == Some("Catalog"))
        });
        let mut sonuc = Vec::new();
        if let Some(p) = kok.and_then(|k| k.get("Pages")) {
            self.sayfa_gez(p, None, &mut HashSet::new(), &mut sonuc, 0);
        }
        if sonuc.is_empty() {
            let mut nolar: Vec<_> = self.nesneler.iter().filter(|(_, (n, _))| {
                n.sozluk().is_some_and(|s| self.al(s, "Type").ad() == Some("Page"))
            }).collect();
            nolar.sort_by_key(|(no, _)| **no);
            for (_, (n, _)) in nolar {
                self.sayfa_gez(n, None, &mut HashSet::new(), &mut sonuc, 0);
            }
        }
        sonuc
    }

    fn sayfa_gez<'b>(
        &'b self, n: &'b Nesne, miras: Option<&'b Sozluk>, gorulen: &mut HashSet<u32>,
        sonuc: &mut Vec<(&'b Sozluk, &'b Sozluk)>, derinlik: u32,
    ) {
        if let Nesne::Ref(r) = n {
            if !gorulen.insert(*r) {
                return;
            }
        }
        let Some(s) = self.coz(n).sozluk() else { return };
        if derinlik > EN_COK_DERINLIK {
            return;
        }
        let kaynak = self.al(s, "Resources").sozluk().or(miras);
        if let Nesne::Dizi(cocuk) = self.al(s, "Kids") {
            for c in cocuk {
                self.sayfa_gez(c, kaynak, gorulen, sonuc, derinlik + 1);
            }
        } else {
            sonuc.push((s, kaynak.unwrap_or(s)));
        }
    }
}

/// "12 0 obj" onundeki nesne numarasi.
fn nesne_no(once: &[u8]) -> Option<u32> {
    let kirp = |b: &[u8], f: fn(u8) -> bool| b.iter().rposition(|c| !f(*c)).map_or(0, |p| p + 1);
    let a = kirp(once, bosluk);
    let nesil = kirp(&once[..a], |c| c.is_ascii_digit());
    let c = kirp(&once[..nesil], bosluk);
    let no = kirp(&once[..c], |c| c.is_ascii_digit());
    if nesil == a || c == nesil || no == c {
        return None;
    }
    std::str::from_utf8(&once[no..c]).ok()?.parse().ok()
}

// ---------------------------------------------------------------------------
// Yazi tipleri
// ---------------------------------------------------------------------------

struct YaziTipi {
    iki_bayt: bool,
    harita: HashMap<u32, String>,
    genislik: HashMap<u32, f64>,
    varsayilan: f64,
    olcek: f64,
}

impl YaziTipi {
    /// Yazi tipi secilmemis icerik icin: Windows Latin.
    fn duz() -> Self {
        YaziTipi {
            iki_bayt: false,
            harita: (32..256).map(|k| (k, winansi(k as u8).to_string())).collect(),
            genislik: HashMap::new(),
            varsayilan: 500.0,
            olcek: 0.001,
        }
    }

    fn kur(belge: &Belge, s: &Sozluk) -> Self {
        let tur = belge.al(s, "Subtype").ad().unwrap_or_default();
        let bilesik = tur == "Type0";
        let mut t = YaziTipi { iki_bayt: bilesik, harita: HashMap::new(), ..Self::duz() };
        if let Some(c) = s.get("ToUnicode").and_then(|n| belge.akis(n)) {
            let tek = cmap_oku(&c, &mut t.harita);
            t.iki_bayt &= !tek;
        }
        if bilesik {
            t.varsayilan = 1000.0;
            let alt = match belge.al(s, "DescendantFonts") {
                Nesne::Dizi(d) => d.first().and_then(|n| belge.coz(n).sozluk()),
                n => n.sozluk(),
            };
            if let Some(alt) = alt {
                if let Some(d) = belge.al(alt, "DW").sayi() {
                    t.varsayilan = d;
                }
                if let Nesne::Dizi(w) = belge.al(alt, "W") {
                    t.cid_genislik(belge, w);
                }
            }
            return t;
        }
        let ilk = belge.al(s, "FirstChar").sayi().unwrap_or(0.0) as u32;
        if let Nesne::Dizi(w) = belge.al(s, "Widths") {
            for (i, g) in w.iter().enumerate().take(256) {
                if let Some(g) = belge.coz(g).sayi() {
                    t.genislik.insert(ilk.saturating_add(i as u32), g);
                }
            }
        }
        if let Nesne::Dizi(m) = belge.al(s, "FontMatrix") {
            if let Some(a) = m.first().and_then(Nesne::sayi).filter(|a| *a != 0.0) {
                t.olcek = a.abs();
            }
        }
        t.kodlama(belge, s, tur == "Type3");
        t
    }

    fn cid_genislik(&mut self, belge: &Belge, w: &[Nesne]) {
        let mut i = 0;
        while i + 1 < w.len() && self.genislik.len() < EN_COK_ESLEME {
            let ilk = belge.coz(&w[i]).sayi().unwrap_or(0.0) as u32;
            if let Nesne::Dizi(d) = belge.coz(&w[i + 1]) {
                for (k, g) in d.iter().enumerate().take(65_536) {
                    if self.genislik.len() >= EN_COK_ESLEME {
                        return;
                    }
                    self.genislik.insert(ilk.saturating_add(k as u32), belge.coz(g).sayi().unwrap_or(0.0));
                }
                i += 2;
            } else {
                let son = belge.coz(&w[i + 1]).sayi().unwrap_or(0.0) as u32;
                let g = w.get(i + 2).and_then(|n| belge.coz(n).sayi()).unwrap_or(0.0);
                for k in ilk..=son.min(65_535) {
                    if self.genislik.len() >= EN_COK_ESLEME {
                        return;
                    }
                    self.genislik.insert(k, g);
                }
                i += 3;
            }
        }
    }

    /// ToUnicode'un bilmedigi tek baytlik kodlari Encoding ile doldurur.
    fn kodlama(&mut self, belge: &Belge, s: &Sozluk, tip3: bool) {
        let kod = belge.al(s, "Encoding");
        let mut ekle = |k: u32, m: String| {
            self.harita.entry(k).or_insert(m);
        };
        if let Some(Nesne::Dizi(fark)) = kod.sozluk().map(|e| belge.al(e, "Differences")) {
            let mut k = 0u32;
            for n in fark {
                match belge.coz(n) {
                    Nesne::Sayi(s) => k = *s as u32,
                    Nesne::Ad(ad) => {
                        ekle(k, glif_adi(ad).unwrap_or_else(|| BILINMEYEN.to_string()));
                        k = k.saturating_add(1);
                    }
                    _ => {}
                }
            }
        }
        if tip3 {
            return;
        }
        // Kodlamasiz TeX metin yazi tipleri ligaturleri dusuk kodlarda tutar.
        let ad = belge.al(s, "BaseFont").ad().unwrap_or_default();
        let ad = ad.split_once('+').map_or(ad, |(_, a)| a);
        if matches!(kod, Nesne::Bos) && ["CMR", "CMBX", "CMTI", "CMSL", "CMSS"].iter().any(|o| ad.starts_with(o)) {
            for (k, m) in ["ff", "fi", "fl", "ffi", "ffl"].iter().enumerate() {
                ekle(11 + k as u32, m.to_string());
            }
        }
        for k in 32..256 {
            ekle(k, winansi(k as u8).to_string());
        }
    }
}

fn utf16(b: &[u8]) -> String {
    if b.len() == 1 {
        return winansi(b[0]).to_string();
    }
    let birim: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
    String::from_utf16_lossy(&birim)
}

fn kod_degeri(b: &[u8]) -> u32 {
    b.iter().take(4).fold(0, |a, c| a << 8 | u32::from(*c))
}

/// Eslemeleri haritaya ekler; kod alani yalniz tek baytliksa true.
fn cmap_oku(veri: &[u8], harita: &mut HashMap<u32, String>) -> bool {
    let mut o = Okuyucu { b: veri, i: 0 };
    let mut yigin: Vec<Nesne> = Vec::new();
    let (mut tek, mut cok) = (false, false);
    while let Some(n) = o.sonraki(0) {
        let Nesne::Islec(is) = &n else {
            yigin.push(n);
            continue;
        };
        match is.as_slice() {
            b"endcodespacerange" => {
                for n in &yigin {
                    if let Nesne::Dizgi(d) = n {
                        *(if d.len() == 1 { &mut tek } else { &mut cok }) = true;
                    }
                }
            }
            b"endbfchar" => {
                for c in yigin.chunks_exact(2) {
                    if let (Nesne::Dizgi(k), Nesne::Dizgi(h)) = (&c[0], &c[1]) {
                        harita.insert(kod_degeri(k), utf16(h));
                    }
                }
            }
            b"endbfrange" => {
                for c in yigin.chunks_exact(3) {
                    let (Nesne::Dizgi(a), Nesne::Dizgi(z)) = (&c[0], &c[1]) else { continue };
                    let (a, z) = (kod_degeri(a), kod_degeri(z));
                    for k in a..=z.min(a.saturating_add(65_535)) {
                        if harita.len() >= EN_COK_ESLEME {
                            break;
                        }
                        let fark = k - a;
                        let metin = match &c[2] {
                            Nesne::Dizgi(h) if h.len() >= 2 => {
                                let mut h = h.clone();
                                let n = h.len();
                                let son = u16::from_be_bytes([h[n - 2], h[n - 1]]).wrapping_add(fark as u16);
                                h[n - 2..].copy_from_slice(&son.to_be_bytes());
                                utf16(&h)
                            }
                            Nesne::Dizgi(h) if h.len() == 1 => winansi(h[0].wrapping_add(fark as u8)).to_string(),
                            Nesne::Dizi(d) => match d.get(fark as usize) {
                                Some(Nesne::Dizgi(h)) => utf16(h),
                                _ => break,
                            },
                            _ => break,
                        };
                        harita.insert(k, metin);
                    }
                }
            }
            _ => {}
        }
        yigin.clear();
    }
    tek && !cok
}

pub fn winansi(b: u8) -> char {
    const UST: [char; 32] = [
        '€', BILINMEYEN, '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', BILINMEYEN, 'Ž', BILINMEYEN,
        BILINMEYEN, '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', BILINMEYEN, 'ž', 'Ÿ',
    ];
    if (0x80..0xA0).contains(&b) { UST[usize::from(b - 0x80)] } else { b as char }
}

fn glif_adi(ad: &str) -> Option<String> {
    const ADLAR: &str = "exclam ! quotedbl \" numbersign # dollar $ percent % ampersand & quotesingle ' \
        parenleft ( parenright ) asterisk * plus + comma , hyphen - period . slash / zero 0 one 1 two 2 three 3 four 4 \
        five 5 six 6 seven 7 eight 8 nine 9 colon : semicolon ; less < equal = greater > question ? at @ \
        bracketleft [ backslash \\ bracketright ] asciicircum ^ underscore _ grave ` braceleft { bar | braceright } \
        asciitilde ~ quoteleft ‘ quoteright ’ quotedblleft “ quotedblright ” endash – emdash — bullet • ellipsis … \
        fi fi fl fl ff ff ffi ffi ffl ffl dotlessi ı idotless ı dotlessj j Idotaccent İ Idot İ gbreve ğ Gbreve Ğ \
        scedilla ş Scedilla Ş ccedilla ç Ccedilla Ç odieresis ö Odieresis Ö udieresis ü Udieresis Ü acircumflex â \
        Acircumflex Â icircumflex î Icircumflex Î ucircumflex û Ucircumflex Û adieresis ä Adieresis Ä eacute é \
        Eacute É egrave è agrave à aacute á oacute ó iacute í uacute ú ntilde ñ germandbls ß aring å Aring Å \
        oslash ø ae æ degree ° mu μ multiply × divide ÷ plusminus ± minus − periodcentered · dotmath ⋅ section § \
        copyright © registered ® trademark ™ onehalf ½ onequarter ¼ onesuperior ¹ twosuperior ² threesuperior ³ \
        alpha α beta β gamma γ delta δ epsilon ε epsilon1 ε zeta ζ eta η theta θ theta1 θ iota ι kappa κ lambda λ \
        nu ν xi ξ pi π rho ρ sigma σ sigma1 ς tau τ upsilon υ phi φ phi1 φ chi χ psi ψ omega ω Gamma Γ Delta Δ \
        Theta Θ Lambda Λ Xi Ξ Pi Π Sigma Σ Phi Φ Psi Ψ Omega Ω infinity ∞ integral ∫ integraltext ∫ integraldisplay ∫ \
        summation ∑ summationtext ∑ summationdisplay ∑ product ∏ radical √ radicalbig √ partialdiff ∂ nabla ∇ \
        gradient ∇ lessequal ≤ greaterequal ≥ notequal ≠ equivalence ≡ approxequal ≈ similar ∼ proportional ∝ \
        arrowright → arrowleft ← arrowboth ↔ arrowdblright ⇒ arrowdblboth ⇔ element ∈ propersubset ⊂ union ∪ \
        intersection ∩ perpendicular ⊥ parallel ∥ angle ∠ prime ′ asteriskmath ∗ universal ∀ existential ∃ lscript ℓ \
        angbracketleft ⟨ angbracketright ⟩ softhyphen \u{AD} Euro € guillemotleft « guillemotright »";
    let ad = ad.split_once('.').map_or(ad, |(a, _)| a);
    if ad.chars().count() == 1 {
        return Some(ad.into());
    }
    if matches!(ad, "space" | "nbspace") {
        return Some(" ".into());
    }
    let mut p = ADLAR.split_whitespace();
    while let (Some(a), Some(h)) = (p.next(), p.next()) {
        if a == ad {
            return Some(h.into());
        }
    }
    if let Some(h) = ad.strip_prefix("uni").filter(|h| h.len() >= 4 && h.len() % 4 == 0 && h.is_ascii()) {
        return Some(utf16(&onaltilik(h.as_bytes())));
    }
    if let Some(c) = ad.strip_prefix('u').filter(|h| (4..=6).contains(&h.len())).and_then(|h| u32::from_str_radix(h, 16).ok()) {
        return char::from_u32(c).map(String::from);
    }
    ad.contains('_').then(|| ad.split('_').map(glif_adi).collect()).flatten()
}

// ---------------------------------------------------------------------------
// Icerik calistirma
// ---------------------------------------------------------------------------

/// `a` once, `b` sonra uygulanir.
fn carp(a: &Matris, b: &Matris) -> Matris {
    [
        a[0] * b[0] + a[1] * b[2],
        a[0] * b[1] + a[1] * b[3],
        a[2] * b[0] + a[3] * b[2],
        a[2] * b[1] + a[3] * b[3],
        a[4] * b[0] + a[5] * b[2] + b[4],
        a[4] * b[1] + a[5] * b[3] + b[5],
    ]
}

fn matris(n: &[Nesne]) -> Option<Matris> {
    let v: Vec<f64> = n.iter().filter_map(Nesne::sayi).collect();
    v.try_into().ok()
}

#[derive(Clone)]
struct Durum {
    ctm: Matris,
    tip: Rc<YaziTipi>,
    boyut: f64,
    harf_ara: f64,
    kelime_ara: f64,
    yatay: f64,
    satir_ara: f64,
    yukselti: f64,
}

struct Yazar<'a> {
    belge: &'a Belge<'a>,
    tipler: HashMap<u32, Rc<YaziTipi>>,
    duz: Rc<YaziTipi>,
    cikti: String,
    sayi: usize,
    limit: usize,
    butce: usize,
    /// Son yazinin bittigi yer ve harf boyu.
    son: Option<(f64, f64, f64)>,
    /// Acik isaretli icerikler; ActualText tasiyan bir kez yazilir.
    isaretler: Vec<Option<String>>,
}

impl Yazar<'_> {
    fn tip_bul(&mut self, kaynak: &Sozluk, ad: &str) -> Rc<YaziTipi> {
        let belge = self.belge;
        let Some(n) = belge.al(kaynak, "Font").sozluk().and_then(|f| f.get(ad)) else { return self.duz.clone() };
        if let Nesne::Ref(r) = n {
            if let Some(t) = self.tipler.get(r) {
                return t.clone();
            }
        }
        let Some(s) = belge.coz(n).sozluk() else { return self.duz.clone() };
        let t = Rc::new(YaziTipi::kur(belge, s));
        if let Nesne::Ref(r) = n {
            self.tipler.insert(*r, t.clone());
        }
        t
    }

    fn calistir(&mut self, veri: &[u8], kaynak: &Sozluk, ctm: Matris, derinlik: u32) {
        let mut d = Durum {
            ctm, tip: self.duz.clone(), boyut: 1.0, harf_ara: 0.0, kelime_ara: 0.0, yatay: 1.0, satir_ara: 0.0, yukselti: 0.0,
        };
        let mut yigin: Vec<Durum> = Vec::new();
        let (mut tm, mut satir) = (BIRIM, BIRIM);
        let mut arg: Vec<Nesne> = Vec::new();
        let mut o = Okuyucu { b: veri, i: 0 };
        let isaret_tabani = self.isaretler.len();
        while let Some(n) = o.sonraki(0) {
            let Nesne::Islec(is) = &n else {
                if arg.len() < 64 {
                    arg.push(n);
                }
                continue;
            };
            if self.butce == 0 || self.sayi >= self.limit {
                break;
            }
            self.butce -= 1;
            let s = |i: usize| arg.get(i).and_then(Nesne::sayi).unwrap_or(0.0);
            let mut alt_satir = |tm: &mut Matris, x: f64, y: f64| {
                satir = carp(&[1.0, 0.0, 0.0, 1.0, x, y], &satir);
                *tm = satir;
            };
            match is.as_slice() {
                b"q" if yigin.len() < 256 => yigin.push(d.clone()),
                b"Q" => {
                    if let Some(e) = yigin.pop() {
                        d = e;
                    }
                }
                b"cm" => {
                    if let Some(m) = matris(&arg) {
                        d.ctm = carp(&m, &d.ctm);
                    }
                }
                b"BT" => (tm, satir) = (BIRIM, BIRIM),
                b"Tf" => {
                    if let Some(ad) = arg.first().and_then(Nesne::ad) {
                        d.tip = self.tip_bul(kaynak, ad);
                    }
                    d.boyut = s(1);
                }
                b"Tc" => d.harf_ara = s(0),
                b"Tw" => d.kelime_ara = s(0),
                b"Tz" => d.yatay = s(0) / 100.0,
                b"TL" => d.satir_ara = s(0),
                b"Ts" => d.yukselti = s(0),
                b"Td" => alt_satir(&mut tm, s(0), s(1)),
                b"TD" => {
                    d.satir_ara = -s(1);
                    alt_satir(&mut tm, s(0), s(1));
                }
                b"T*" => alt_satir(&mut tm, 0.0, -d.satir_ara),
                b"Tm" => {
                    if let Some(m) = matris(&arg) {
                        (tm, satir) = (m, m);
                    }
                }
                b"Tj" | b"'" | b"\"" => {
                    if is[0] == b'"' {
                        (d.kelime_ara, d.harf_ara) = (s(0), s(1));
                    }
                    if is[0] != b'T' {
                        alt_satir(&mut tm, 0.0, -d.satir_ara);
                    }
                    if let Some(Nesne::Dizgi(b)) = arg.last() {
                        self.goster(b, &d, &mut tm);
                    }
                }
                b"TJ" => {
                    if let Some(Nesne::Dizi(l)) = arg.last() {
                        for n in l {
                            match n {
                                Nesne::Dizgi(b) => self.goster(b, &d, &mut tm),
                                Nesne::Sayi(k) => ilerlet(&mut tm, -k / 1000.0 * d.boyut * d.yatay),
                                _ => {}
                            }
                        }
                    }
                }
                b"BMC" => self.isaretler.push(None),
                b"BDC" => {
                    let ozellik = match arg.get(1) {
                        Some(Nesne::Ad(ad)) => self.belge.al(kaynak, "Properties").sozluk().map(|p| self.belge.al(p, ad)),
                        n => n,
                    };
                    let metin = match ozellik.and_then(Nesne::sozluk).map(|o| self.belge.al(o, "ActualText")) {
                        Some(Nesne::Dizgi(b)) => Some(metin_dizgisi(b)),
                        _ => None,
                    };
                    self.isaretler.push(metin);
                }
                b"EMC" if self.isaretler.len() > isaret_tabani => {
                    self.isaretler.pop();
                }
                b"Do" => {
                    if let Some(ad) = arg.first().and_then(Nesne::ad) {
                        self.form(kaynak, ad, &d.ctm, derinlik);
                    }
                }
                b"ID" => {
                    // Satir ici goruntu: verisi metin sayilmasin.
                    let mut i = o.i;
                    o.i = loop {
                        match bul(veri, b"EI", i) {
                            Some(p) if bosluk(veri[p - 1]) && veri.get(p + 2).is_none_or(|c| bosluk(*c)) => break p + 2,
                            Some(p) => i = p + 2,
                            None => break veri.len(),
                        }
                    };
                }
                _ => {}
            }
            arg.clear();
        }
        self.isaretler.truncate(isaret_tabani);
    }

    fn form(&mut self, kaynak: &Sozluk, ad: &str, ctm: &Matris, derinlik: u32) {
        let belge = self.belge;
        let Some(n) = belge.al(kaynak, "XObject").sozluk().and_then(|x| x.get(ad)) else { return };
        let Some(s) = belge.coz(n).sozluk() else { return };
        if derinlik >= 8 || belge.al(s, "Subtype").ad() != Some("Form") {
            return;
        }
        let Some(veri) = belge.akis(n) else { return };
        let m = if let Nesne::Dizi(m) = belge.al(s, "Matrix") { matris(m) } else { None };
        let ic = belge.al(s, "Resources").sozluk().unwrap_or(kaynak);
        self.calistir(&veri, ic, carp(&m.unwrap_or(BIRIM), ctm), derinlik + 1);
    }

    fn goster(&mut self, b: &[u8], d: &Durum, tm: &mut Matris) {
        let t = &d.tip;
        let mut metin = String::new();
        let mut yol = 0.0;
        for k in b.chunks(if t.iki_bayt { 2 } else { 1 }) {
            let kod = kod_degeri(k);
            match t.harita.get(&kod) {
                Some(m) => metin.push_str(m),
                None => metin.push(BILINMEYEN),
            }
            let g = t.genislik.get(&kod).copied().unwrap_or(t.varsayilan) * t.olcek * d.boyut;
            let kelime = if kod == 32 && !t.iki_bayt { d.kelime_ara } else { 0.0 };
            yol += (g + d.harf_ara + kelime) * d.yatay;
        }
        if let Some(gercek) = self.isaretler.iter_mut().rev().find_map(Option::as_mut) {
            metin = std::mem::take(gercek);
        }
        let bas = carp(&[d.boyut * d.yatay, 0.0, 0.0, d.boyut, 0.0, d.yukselti], &carp(tm, &d.ctm));
        ilerlet(tm, yol);
        let bit = carp(&[1.0, 0.0, 0.0, 1.0, 0.0, d.yukselti], &carp(tm, &d.ctm));
        self.yaz(&metin, &bas, (bit[4], bit[5]));
    }

    /// Konum farkindan satir, bosluk, us ve alt simge cikarir.
    fn yaz(&mut self, metin: &str, m: &Matris, bit: (f64, f64)) {
        let boy = m[2].hypot(m[3]);
        if let Some((x, y, eski)) = self.son.filter(|_| !metin.is_empty()) {
            let en = m[0].hypot(m[1]).max(1e-9);
            let (fx, fy) = (m[4] - x, m[5] - y);
            let yan = (fx * m[0] + fy * m[1]) / en;
            let dik = (fx * m[2] + fy * m[3]) / boy.max(1e-9);
            let buyuk = boy.max(eski);
            if dik.abs() > 0.6 * buyuk {
                self.ayir('\n');
            } else if boy < 0.85 * eski && dik.abs() > 0.12 * eski && yan < 0.5 * buyuk && !metin.trim().is_empty() {
                self.harf(if dik > 0.0 { '^' } else { '_' });
            } else if yan > 0.2 * buyuk || yan < -0.5 * buyuk {
                self.ayir(' ');
            }
        }
        for c in metin.chars() {
            self.harf(c);
        }
        self.son = Some((bit.0, bit.1, if metin.trim().is_empty() { self.son.map_or(boy, |s| s.2) } else { boy }));
    }

    fn ayir(&mut self, c: char) {
        if c == '\n' && self.cikti.ends_with(' ') {
            self.cikti.pop();
            self.sayi -= 1;
        }
        if !self.cikti.is_empty() && !self.cikti.ends_with(char::is_whitespace) {
            self.cikti.push(c);
            self.sayi += 1;
        }
    }

    fn harf(&mut self, c: char) {
        const BITISIK: [&str; 7] = ["ff", "fi", "fl", "ffi", "ffl", "st", "st"];
        let n = c as u32;
        let c = match n {
            0xFB00..=0xFB06 => {
                let m = BITISIK[(n - 0xFB00) as usize];
                self.cikti.push_str(m);
                self.sayi += m.len();
                return;
            }
            // Matematik italik / kalin harfler: duz karsiligi.
            0x210E => 'h',
            0x1D400..=0x1D6A3 => {
                let k = ((n - 0x1D400) % 52) as u8;
                (if k < 26 { b'A' + k } else { b'a' + k - 26 }) as char
            }
            0x1D6A4 => 'ı',
            0x1D6A8..=0x1D7CB => match (n - 0x1D6A8) % 58 {
                17 => 'Θ',
                k @ 0..=24 => char::from_u32(0x391 + k).unwrap_or(c),
                25 => '∇',
                k @ 26..=50 => char::from_u32(0x3B1 + k - 26).unwrap_or(c),
                51 => '∂',
                _ => c,
            },
            0x1D7CE..=0x1D7FF => (b'0' + ((n - 0x1D7CE) % 10) as u8) as char,
            0xAD | 0x200B | 0x2060..=0x2064 | 0xFEFF => return,
            0xE000..=0xF8FF => BILINMEYEN,
            _ if c.is_whitespace() => {
                self.ayir(if c == '\n' { c } else { ' ' });
                return;
            }
            _ if c.is_control() => BILINMEYEN,
            _ => c,
        };
        self.cikti.push(c);
        self.sayi += 1;
    }
}

fn ilerlet(tm: &mut Matris, x: f64) {
    *tm = carp(&[1.0, 0.0, 0.0, 1.0, x, 0.0], tm);
}

/// PDF metin dizgisi: BOM'lu UTF-16 / UTF-8 ya da Latin.
fn metin_dizgisi(b: &[u8]) -> String {
    if let Some(b) = b.strip_prefix(&[0xFE, 0xFF]) {
        // utf16 tek bayti Latin sayar; burada hep cift bayt.
        return if b.len() < 2 { String::new() } else { utf16(b) };
    }
    if let Some(b) = b.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(b).into_owned();
    }
    b.iter().map(|b| winansi(*b)).collect()
}

/// Metni en cok `limit` karakterle ve sayfa sayisiyla dondurur. Metin bos olabilir (taranmis PDF).
pub fn metin_cikar(bayt: &[u8], limit: usize) -> Result<(String, usize), String> {
    let belge = Belge::oku(bayt);
    if belge.sifreli {
        return Err("PDF şifreli/korumalı; metni okunamıyor.".into());
    }
    let mut y = Yazar {
        belge: &belge, tipler: HashMap::new(), duz: Rc::new(YaziTipi::duz()), cikti: String::new(),
        sayi: 0, limit, butce: EN_COK_ISLEC, son: None, isaretler: Vec::new(),
    };
    const EN_COK_BELGE_AKIS: usize = 64 * 1024 * 1024;
    const EN_COK_ICERIK_PARCA: usize = 1024;
    let mut toplam_akis = 0usize;
    let sayfalar = belge.sayfalar();
    for (s, kaynak) in &sayfalar {
        if toplam_akis >= EN_COK_BELGE_AKIS {
            break;
        }
        let icerik = s.get("Contents").map(|n| (n, belge.coz(n)));
        let veri = match icerik {
            Some((_, Nesne::Dizi(d))) => {
                let mut birlesik = Vec::new();
                for n in d.iter().take(EN_COK_ICERIK_PARCA) {
                    let Some(parca) = belge.akis(n) else { continue };
                    let kalan_sayfa = (EN_BUYUK_AKIS as usize).saturating_sub(birlesik.len());
                    let kalan_belge = EN_COK_BELGE_AKIS.saturating_sub(toplam_akis);
                    if parca.len() > kalan_sayfa || parca.len() > kalan_belge {
                        break;
                    }
                    if !birlesik.is_empty() && kalan_sayfa > parca.len() && kalan_belge > parca.len() {
                        birlesik.push(b'\n');
                        toplam_akis += 1;
                    }
                    toplam_akis += parca.len();
                    birlesik.extend_from_slice(&parca);
                }
                birlesik
            }
            Some((n, _)) => {
                let v = belge.akis(n).unwrap_or_default();
                if v.len() > EN_COK_BELGE_AKIS.saturating_sub(toplam_akis) {
                    break;
                }
                toplam_akis += v.len();
                v
            }
            None => continue,
        };
        y.calistir(&veri, kaynak, BIRIM, 0);
        y.ayir('\n');
        y.son = None;
        if y.sayi >= limit {
            break;
        }
    }
    if sayfalar.is_empty() {
        // Sayfa agaci kayip: metin isleci tasiyan her akis denenir.
        let mut nolar: Vec<u32> = belge.nesneler.keys().copied().collect();
        nolar.sort_unstable();
        for no in nolar {
            if y.sayi >= limit || toplam_akis >= EN_COK_BELGE_AKIS {
                break;
            }
            if let Some(v) = belge.akis(&Nesne::Ref(no)).filter(|v| bul(v, b"BT", 0).is_some() && bul(v, b"ET", 0).is_some()) {
                toplam_akis = toplam_akis.saturating_add(v.len());
                y.calistir(&v, &Sozluk::new(), BIRIM, 0);
                y.ayir('\n');
                y.son = None;
            }
        }
    }
    let metin: String = y.cikti.trim().chars().take(limit).collect();
    Ok((turkce_onar(metin), sayfalar.len().max(1)))
}

/// Turkce harfleri Latin-1 kodlariyla gomen eski belgeler: ý þ ð -> ı ş ğ.
fn turkce_onar(metin: String) -> String {
    let isaret = metin.chars().filter(|c| matches!(c, 'ý' | 'þ' | 'ð')).count();
    if isaret < 3 || metin.contains(['ı', 'ş', 'ğ', 'İ', 'Ş', 'Ğ']) {
        return metin;
    }
    metin.chars().map(|c| match c {
        'ý' => 'ı',
        'þ' => 'ş',
        'ð' => 'ğ',
        'Ý' => 'İ',
        'Þ' => 'Ş',
        'Ð' => 'Ğ',
        c => c,
    }).collect()
}

/// Harf orani denetimi: bozuk kodlamali metin modele gitmesin.
pub fn okunakli(metin: &str) -> bool {
    let (mut dolu, mut harf, mut unlu, mut bozuk) = (0usize, 0usize, 0usize, 0usize);
    for c in metin.chars().filter(|c| !c.is_whitespace()) {
        dolu += 1;
        bozuk += usize::from(c == BILINMEYEN || c.is_control());
        if c.is_alphabetic() {
            harf += 1;
            unlu += usize::from("aeıioöuüAEIİOÖUÜâîûéèáíóúyY".contains(c));
        }
    }
    let latin = metin.chars().filter(char::is_ascii_alphabetic).count() * 2 > harf;
    harf > 0 && harf * 100 >= dolu * 35 && bozuk * 100 <= dolu * 15 && (!latin || unlu * 100 >= harf * 15)
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{write::ZlibEncoder, Compression};
    use std::io::Write;

    fn sikistir(b: &[u8]) -> Vec<u8> {
        let mut e = ZlibEncoder::new(Vec::new(), Compression::default());
        e.write_all(b).unwrap();
        e.finish().unwrap()
    }

    fn akis(sozluk: &str, veri: &[u8]) -> Vec<u8> {
        let mut v = format!("<< {sozluk} /Length {} >>\nstream\n", veri.len()).into_bytes();
        v.extend_from_slice(veri);
        v.extend_from_slice(b"\nendstream");
        v
    }

    fn pdf(nesneler: &[(u32, Vec<u8>)]) -> Vec<u8> {
        let mut v = b"%PDF-1.5\n".to_vec();
        for (no, n) in nesneler {
            v.extend_from_slice(format!("{no} 0 obj\n").as_bytes());
            v.extend_from_slice(n);
            v.extend_from_slice(b"\nendobj\n");
        }
        v
    }

    const CMAP: &[u8] = b"begincmap 1 begincodespacerange <0000> <FFFF> endcodespacerange\n\
        2 beginbfchar <0001> <0130> <0002> <0131> endbfchar\n\
        2 beginbfrange <0010> <0029> <0061> <0030> <0031> [<00660069> <D835DC65>] endbfrange endcmap";

    #[test]
    fn cid_yazi_tipi_tounicode_ile_okunur() {
        // Sayfa agaci ve yazi tipi sikistirilmis nesne akisinda; Resources ustten miras.
        let govdeler = ["<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 /Resources << /Font << /F1 4 0 R >> >> >>",
            "<< /Type /Page /Parent 2 0 R /Contents [8 0 R] >>",
            "<< /Type /Font /Subtype /Type0 /Encoding /Identity-H /ToUnicode 9 0 R /DescendantFonts [<< /DW 500 /W [1 [250 250]] >>] >>"];
        let (mut bas, mut govde) = (String::new(), String::new());
        for (i, g) in govdeler.iter().enumerate() {
            bas += &format!("{} {} ", i + 1, govde.len());
            govde += g;
            govde.push(' ');
        }
        let nesne_akisi = sikistir((bas.clone() + &govde).as_bytes());
        // "İcat" + us: x^c; alt satirda TJ ile ayrilmis iki kelime; tirnak isleci yeni satir acar.
        let icerik = b"BT /F1 10 Tf 12 TL 50 700 Td <0001001200100023> Tj 25 0 Td <0031> Tj /F1 6 Tf 5 4 Td <0012> Tj \
            /F1 10 Tf 1 0 0 1 50 680 Tm [<00110010> -20 <0030> -400 <0014>] TJ <0015> ' ET";
        let b = pdf(&[
            (7, akis(&format!("/Type /ObjStm /N 4 /First {} /Filter /FlateDecode", bas.len()), &nesne_akisi)),
            (8, akis("/Filter /FlateDecode", &sikistir(icerik))),
            (9, akis("/Filter [/FlateDecode]", &sikistir(CMAP))),
        ]);
        let (m, sayfa) = metin_cikar(&b, 1000).unwrap();
        assert_eq!((m.as_str(), sayfa), ("İcat x^c\nbafi e\nf", 1));
        assert_eq!(metin_cikar(&b, 4).unwrap().0, "İcat");
    }

    #[test]
    fn nesne_akisi_siniri_ve_acma_butcesi() {
        let b = pdf(&[
            (7, akis("/Type /ObjStm /N 2 /First 10", b"5 0 6 2   1 2 ")),
            (9, akis("/Filter /FlateDecode", &sikistir(&vec![b' '; 1 << 20]))),
        ]);
        let belge = Belge::oku(&b);
        let mut nolar: Vec<u32> = belge.nesneler.keys().copied().collect();
        nolar.sort_unstable();
        assert_eq!(nolar, [5, 6, 7, 9]);
        let acilan = (0..100).filter(|_| belge.akis(&Nesne::Ref(9)).is_some()).count();
        assert!((5..=9).contains(&acilan), "{acilan}");
    }

    #[test]
    fn haritasiz_cid_bozuk_sayilir() {
        let b = pdf(&[
            (1, b"<< /Type /Catalog /Pages 2 0 R >>".to_vec()),
            (2, b"<< /Type /Pages /Kids [3 0 R] >>".to_vec()),
            (3, b"<< /Type /Page /Contents 5 0 R /Resources << /Font << /F1 4 0 R >> >> >>".to_vec()),
            (4, b"<< /Type /Font /Subtype /Type0 /Encoding /Identity-H >>".to_vec()),
            (5, akis("", b"BT /F1 9 Tf <00010002000300040005> Tj ET")),
        ]);
        let (m, _) = metin_cikar(&b, 1000).unwrap();
        assert!(!m.is_empty() && !okunakli(&m));
    }

    #[test]
    fn actualtext_ve_differences() {
        let b = pdf(&[
            (1, b"<< /Type /Catalog /Pages 2 0 R >>".to_vec()),
            (2, b"<< /Type /Pages /Kids [3 0 R 2 0 R] >>".to_vec()),
            (3, b"<< /Type /Page /Contents 5 0 R /Resources << /Font << /F1 4 0 R >> >> >>".to_vec()),
            (4, b"<< /Type /Font /Subtype /Type1 /Encoding << /Differences [1 /gbreve /f_i /uni0130 /bilinmez] >> >>".to_vec()),
            (5, akis("", b"BT /F1 9 Tf (da\\001) Tj /Span << /ActualText (\xFE\xFF\x01\x31) >> BDC (xx) Tj (y) Tj EMC (\\002\\003) Tj ET")),
        ]);
        assert_eq!(metin_cikar(&b, 1000).unwrap().0, "dağıfiİ");
    }

    #[test]
    fn sifreli_ve_bozuk_girdi() {
        let mut b = pdf(&[(1, b"<< /Type /Catalog >>".to_vec())]);
        b.extend_from_slice(b"trailer << /Root 1 0 R /Encrypt 9 0 R >>");
        assert!(metin_cikar(&b, 100).unwrap_err().contains("şifreli"));
        for b in [&b""[..], b"1 0 obj", b"1 0 obj << /A [ ( ", b"1 0 obj << /Length 99999999999 >> stream\nBT", b"obj obj 0 obj <<<<<<"] {
            assert_eq!(metin_cikar(b, 100).unwrap().0, "");
        }
        assert_eq!(metin_cikar("[".repeat(100_000).as_bytes(), 100).unwrap().0, "");
        let derin = [b"1 0 obj ".to_vec(), b"[".repeat(100_000)].concat();
        assert_eq!(metin_cikar(&derin, 100).unwrap().0, "");
    }

    #[test]
    fn okunaklilik() {
        assert!(okunakli("Bir cismin ivmesi net kuvvetle doğru orantılıdır: F = m·a"));
        assert!(okunakli("int main(void) { for (int i = 0; i < 10; i++) printf(\"%d\", i); return 0; }"));
        assert!(!okunakli("\u{1}\u{2}#$ %&/ ()=? 0912 ¤¤¤ a"));
        assert!(!okunakli("Xq kjwz plmtr vbn ghjk tzxcv wrtp sdfgh"));
        assert!(!okunakli(""));
        assert_eq!(turkce_onar("ýþýk ðð Ýz".into()), "ışık ğğ İz");
        assert_eq!(turkce_onar("ý bir kez".into()), "ý bir kez");
    }

    #[test]
    fn ascii85_acilir() {
        assert_eq!(ascii85(b"9jqo^BlbD-~>"), b"Man is d");
    }

    #[test]
    fn cid_genislik_sinirlanir_ve_fallback_limit_durur() {
        let belge = Belge::default();
        let mut t = YaziTipi::duz();
        let mut w = Vec::new();
        for i in 0..10 {
            w.push(Nesne::Sayi(0.0));
            w.push(Nesne::Sayi(65_535.0));
            w.push(Nesne::Sayi((i + 1) as f64));
        }
        t.cid_genislik(&belge, &w);
        assert!(t.genislik.len() <= EN_COK_ESLEME);
        // Fallback yolunda limit dolunca erken durur.
        let b = pdf(&[
            (1, akis("", b"BT (aaaaaaaaaaaa) Tj ET")),
            (2, akis("", b"BT (bbbbbbbbbbbb) Tj ET")),
        ]);
        let (m, _) = metin_cikar(&b, 5).unwrap();
        assert_eq!(m, "aaaaa");
    }
}
