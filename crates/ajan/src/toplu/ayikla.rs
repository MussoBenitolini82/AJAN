//! Sayfa ayırırken alınmayan sayfalara ait resim, metin ve form değerlerini dışarıda bırakır.
//!
//! Çoğu PDF'te bütün sayfalar tek bir kaynak listesini paylaşır; liste olduğu gibi alınırsa öbür
//! sayfaların resimleri de yeni dosyaya geçer. Burada her sayfanın içeriğinde gerçekten geçen adlar
//! bulunur, liste ona indirilir. İçeriği güvenle okunamayan sayfada liste eksiltilmez: görüntüyü
//! bozmaktansa kullanıcı uyarılır.
use super::pdf::{genis_yiginda, Belge};
use lopdf::{Dictionary, Document, Object, ObjectId, Stream};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;

const XOBJECT: usize = 0;
const FONT: usize = 1;
const EXTGSTATE: usize = 2;
const COLORSPACE: usize = 3;
const PATTERN: usize = 4;
const SHADING: usize = 5;
const PROPERTIES: usize = 6;
const TURLER: [&[u8]; 7] = [b"XObject", b"Font", b"ExtGState", b"ColorSpace", b"Pattern", b"Shading", b"Properties"];

/// Türüne göre kullanılan kaynak adları.
type Adlar = [HashSet<Vec<u8>>; 7];

fn bosluk(c: u8) -> bool {
    matches!(c, 0 | 9 | 10 | 12 | 13 | 32)
}

fn ayirac(c: u8) -> bool {
    bosluk(c) || b"()<>[]{}/%".contains(&c)
}

fn ad_oku(b: &[u8], i: &mut usize) -> Vec<u8> {
    let mut ad = vec![];
    while let Some(c) = b.get(*i).filter(|c| !ayirac(**c)) {
        let onalti = (*c == b'#').then(|| u8::from_str_radix(std::str::from_utf8(b.get(*i + 1..*i + 3)?).ok()?, 16).ok()).flatten();
        ad.push(onalti.unwrap_or(*c));
        *i += if onalti.is_some() { 3 } else { 1 };
    }
    ad
}

/// İçerikte geçen kaynak adları; beklenmeyen bir şey varsa `None`.
fn adlari_bul(b: &[u8]) -> Option<Adlar> {
    let mut v = Adlar::default();
    let (mut i, mut derin, mut son) = (0, 0u32, None::<Vec<u8>>);
    // Gömülü resmin sözlüğünde geçen adlar
    let mut resim: Option<Vec<Vec<u8>>> = None;
    while let Some(&c) = b.get(i) {
        i += 1;
        match c {
            _ if bosluk(c) => {}
            b'%' => {
                while let Some(c) = b.get(i).filter(|c| !matches!(c, 10 | 13)) {
                    // Ikili veri yorum sanılmış demektir.
                    if *c < 9 {
                        return None;
                    }
                    i += 1;
                }
            }
            b'(' => {
                let mut acik = 1;
                while acik > 0 {
                    match b.get(i)? {
                        b'\\' => i += 1,
                        b'(' => acik += 1,
                        b')' => acik -= 1,
                        _ => {}
                    }
                    i += 1;
                }
            }
            b'<' if b.get(i) == Some(&b'<') => {
                i += 1;
                derin += 1;
            }
            b'>' if b.get(i) == Some(&b'>') => {
                i += 1;
                derin = derin.checked_sub(1)?;
            }
            b'<' => loop {
                let c = *b.get(i)?;
                i += 1;
                match c {
                    b'>' => break,
                    _ if bosluk(c) || c.is_ascii_hexdigit() => {}
                    _ => return None,
                }
            },
            b'[' | b']' => {}
            b'/' => {
                let ad = ad_oku(b, &mut i);
                if let Some(r) = &mut resim {
                    r.push(ad);
                } else if derin == 0 {
                    son = Some(ad);
                }
            }
            b')' | b'>' | b'{' | b'}' => return None,
            _ => {
                let bas = i - 1;
                while b.get(i).is_some_and(|c| !ayirac(*c)) {
                    i += 1;
                }
                let s = &b[bas..i];
                if matches!(s, b"true" | b"false" | b"null") {
                    continue;
                }
                if c.is_ascii_digit() || b"+-.".contains(&c) {
                    if !s.iter().all(|c| c.is_ascii_digit() || b"+-.".contains(c)) {
                        return None;
                    }
                    continue;
                }
                if derin > 0 {
                    return None;
                }
                let ad = son.take();
                let tur = match s {
                    b"Do" => XOBJECT,
                    b"Tf" => FONT,
                    b"gs" => EXTGSTATE,
                    b"cs" | b"CS" => COLORSPACE,
                    b"scn" | b"SCN" => PATTERN,
                    b"sh" => SHADING,
                    b"BDC" | b"DP" => PROPERTIES,
                    b"BI" if resim.is_none() => {
                        resim = Some(vec![]);
                        continue;
                    }
                    b"ID" => {
                        v[COLORSPACE].extend(resim.take()?);
                        i = resim_sonu(b, i, &mut v)?;
                        continue;
                    }
                    b"b" | b"B" | b"b*" | b"B*" | b"BMC" | b"BT" | b"BX" | b"c" | b"cm" | b"d" | b"d0" | b"d1" | b"EMC" | b"ET"
                    | b"EX" | b"f" | b"F" | b"f*" | b"G" | b"g" | b"h" | b"i" | b"j" | b"J" | b"K" | b"k" | b"l" | b"m" | b"M"
                    | b"MP" | b"n" | b"q" | b"Q" | b"re" | b"RG" | b"rg" | b"ri" | b"s" | b"S" | b"SC" | b"sc" | b"T*" | b"Tc"
                    | b"Td" | b"TD" | b"Tj" | b"TJ" | b"TL" | b"Tm" | b"Tr" | b"Ts" | b"Tw" | b"Tz" | b"v" | b"w" | b"W" | b"W*"
                    | b"y" | b"'" | b"\"" => continue,
                    _ => return None,
                };
                v[tur].extend(ad);
            }
        }
    }
    (derin == 0 && resim.is_none()).then_some(v)
}

/// Gömülü resmin `EI`den sonraki yeri. Erken bulunursa kalan veri ya da asıl `EI` tanınmayan işlem
/// olur ve iş durur; geç bulunursa atlanan yerdeki adlar da kullanılmış sayılır.
fn resim_sonu(b: &[u8], bas: usize, v: &mut Adlar) -> Option<usize> {
    let son = (bas + 1..b.len().checked_sub(1)?).find(|i| {
        b[*i..].starts_with(b"EI") && (bosluk(b[i - 1]) || b[i - 1] == b'>') && b.get(i + 2).is_none_or(|c| ayirac(*c))
    })?;
    let mut i = bas;
    while i < son {
        i += 1;
        if b[i - 1] == b'/' {
            let ad = ad_oku(&b[..son], &mut i);
            v.iter_mut().for_each(|t| {
                t.insert(ad.clone());
            });
        }
    }
    Some(son + 2)
}

/// Akışı açar. `lopdf` yarıda bozulan veriyi sessizce kısaltır; sonundaki sağlama ile denetlenir.
fn ac(s: &Stream, doc: &Document) -> Option<Vec<u8>> {
    use std::io::Read;
    const EN_COK_SUZGEC: usize = 4;
    const EN_COK_ACIK: usize = 32 * 1024 * 1024;
    let suzgec = match s.dict.get_deref(b"Filter", doc) {
        Err(_) => vec![],
        Ok(Object::Name(n)) => vec![n.as_slice()],
        Ok(Object::Array(a)) => a.iter().map(|o| doc.dereference(o).ok()?.1.as_name().ok()).collect::<Option<_>>()?,
        Ok(_) => return None,
    };
    let ek = match s.dict.get_deref(b"DecodeParms", doc) {
        Ok(Object::Array(a)) => a.iter().any(|o| !matches!(o, Object::Null)),
        Ok(Object::Dictionary(d)) => !d.is_empty(),
        _ => false,
    };
    if ek || s.dict.has(b"F") || suzgec.len() > EN_COK_SUZGEC || suzgec.last().is_some_and(|f| *f != b"FlateDecode") {
        return None;
    }
    let mut b = s.content.clone();
    if b.len() > EN_COK_ACIK * 2 {
        return None;
    }
    for f in suzgec {
        let acik = match f {
            b"FlateDecode" => {
                if b.len() > EN_COK_ACIK {
                    return None;
                }
                let mut out = Vec::new();
                flate2::read::ZlibDecoder::new(b.as_slice())
                    .take(EN_COK_ACIK as u64 + 1)
                    .read_to_end(&mut out)
                    .ok()?;
                if out.len() > EN_COK_ACIK {
                    return None;
                }
                let (mut x, mut y) = (1u32, 0u32);
                for p in out.chunks(5000) {
                    for c in p {
                        x += *c as u32;
                        y += x;
                    }
                    (x, y) = (x % 65521, y % 65521);
                }
                let saglama = (y << 16 | x).to_be_bytes();
                // Verinin ardında satır sonu kalmış olabilir.
                if !b[b.len().saturating_sub(8)..].windows(4).any(|w| w == saglama) {
                    return None;
                }
                out
            }
            b"ASCII85Decode" => {
                if b.len() > EN_COK_ACIK * 2 {
                    return None;
                }
                let mut d = Dictionary::new();
                d.set("Filter", Object::Name(f.to_vec()));
                b.truncate(b.trim_ascii_end().len());
                let c = Stream::new(d, b).with_compression(false);
                let out = c.decompressed_content().ok()?;
                if out.len() > EN_COK_ACIK {
                    return None;
                }
                out
            }
            _ => return None,
        };
        b = acik;
    }
    Some(b)
}

fn sozluk<'a>(d: &'a Dictionary, k: &[u8], doc: &'a Document) -> Option<&'a Dictionary> {
    match d.get_deref(k, doc).ok()? {
        Object::Dictionary(d) => Some(d),
        Object::Stream(s) => Some(&s.dict),
        _ => None,
    }
}

fn dizi<'a>(d: &'a Dictionary, k: &[u8], doc: &'a Document) -> &'a [Object] {
    d.get_deref(k, doc).ok().and_then(|o| o.as_array().ok()).map_or(&[], Vec::as_slice)
}

/// Çizim içeren bir akış ve adlarını aradığı kaynak listesi.
struct Icerik<'a> {
    id: ObjectId,
    kapsam: &'a Dictionary,
    /// Kendi listesi yok; adları sayfanınkinden de alınabilir.
    miras: bool,
}

struct Gezgin<'a> {
    doc: &'a Document,
    bellek: &'a mut HashMap<ObjectId, Option<Rc<Adlar>>>,
    kok: &'a Dictionary,
    adlar: Adlar,
    sira: Vec<Icerik<'a>>,
    gorulen: HashSet<(ObjectId, usize)>,
}

impl<'a> Gezgin<'a> {
    fn akis(&mut self, o: &'a Object, ust: &'a Dictionary) {
        let Ok((Some(id), Object::Stream(s))) = self.doc.dereference(o) else { return };
        if s.dict.get(b"Subtype").and_then(Object::as_name).is_ok_and(|t| t == b"Image") {
            return;
        }
        let oz = sozluk(&s.dict, b"Resources", self.doc);
        let kapsam = oz.unwrap_or(ust);
        if self.gorulen.insert((id, kapsam as *const _ as usize)) {
            self.sira.push(Icerik { id, kapsam, miras: oz.is_none() });
        }
    }

    fn yazi_tipi(&mut self, o: &'a Object, ust: &'a Dictionary) {
        let Ok((_, Object::Dictionary(d))) = self.doc.dereference(o) else { return };
        let ust = sozluk(d, b"Resources", self.doc).unwrap_or(ust);
        for (_, o) in sozluk(d, b"CharProcs", self.doc).into_iter().flatten() {
            self.akis(o, ust);
        }
    }

    fn cizim_ayari(&mut self, d: &'a Dictionary, ust: &'a Dictionary) {
        if let Some(o) = sozluk(d, b"SMask", self.doc).and_then(|m| m.get(b"G").ok()) {
            self.akis(o, ust);
        }
        if let Some(o) = dizi(d, b"Font", self.doc).first() {
            self.yazi_tipi(o, ust);
        }
    }

    fn isle(&mut self, adlar: &Adlar, kapsam: &'a Dictionary, miras: bool) {
        let kok = self.kok;
        for (t, tur) in TURLER.iter().enumerate() {
            for liste in [Some(kapsam), miras.then_some(kok)].into_iter().flatten() {
                let Some(l) = sozluk(liste, tur, self.doc) else { continue };
                for o in adlar[t].iter().filter_map(|ad| l.get(ad).ok()) {
                    match t {
                        XOBJECT => self.akis(o, kapsam),
                        FONT => self.yazi_tipi(o, kapsam),
                        EXTGSTATE | PATTERN => {
                            if t == PATTERN {
                                self.akis(o, kapsam);
                            }
                            if let Ok((_, Object::Dictionary(d))) = self.doc.dereference(o) {
                                self.cizim_ayari(d, kapsam);
                                if let Some(d) = sozluk(d, b"ExtGState", self.doc) {
                                    self.cizim_ayari(d, kapsam);
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            if miras {
                self.adlar[t].extend(adlar[t].iter().cloned());
            }
        }
    }

    /// Sıradakileri bitirir; `kok` listesinden kullanılan adlar.
    fn bitir(mut self) -> Option<Adlar> {
        while let Some(i) = self.sira.pop() {
            let doc = self.doc;
            let adlar = self
                .bellek
                .entry(i.id)
                .or_insert_with(|| adlari_bul(&ac(doc.get_object(i.id).ok()?.as_stream().ok()?, doc)?).map(Rc::new))
                .clone()?;
            self.isle(&adlar, i.kapsam, i.miras);
        }
        Some(self.adlar)
    }
}

fn eksilt(liste: &Dictionary, adlar: &Adlar, doc: &Document) -> Dictionary {
    let mut y = Dictionary::new();
    if let Ok(p) = liste.get(b"ProcSet") {
        y.set("ProcSet", p.clone());
    }
    for (t, tur) in TURLER.iter().enumerate() {
        let mut d = Dictionary::new();
        for (ad, o) in sozluk(liste, tur, doc).into_iter().flatten() {
            // Default* renk uzayları içerikte adı geçmeden kullanılır.
            if adlar[t].contains(ad) || (t == COLORSPACE && ad.starts_with(b"Default")) {
                d.set(ad.clone(), o.clone());
            }
        }
        if !d.is_empty() {
            y.set(*tur, d);
        }
    }
    y
}

/// Form alanı düğümünden devralınan özellikler; `Parent` öbür sayfaların alanlarına da götürür.
fn alani_duzle(d: &mut Dictionary, doc: &Document) {
    if !d.get(b"Subtype").and_then(Object::as_name).is_ok_and(|t| t == b"Widget") {
        return;
    }
    let mut ust = d.remove(b"Parent");
    for _ in 0..50 {
        let Some(Ok((_, Object::Dictionary(u)))) = ust.as_ref().map(|o| doc.dereference(o)) else { break };
        for k in [b"FT".as_slice(), b"Ff", b"V", b"DV", b"DA", b"Q", b"MaxLen", b"Opt", b"T", b"TU"] {
            if let (false, Ok(o)) = (d.has(k), u.get(k)) {
                d.set(k, o.clone());
            }
        }
        ust = u.get(b"Parent").ok().cloned();
    }
}

/// `alt` anahtarlarıyla ulaşılan bütün düğümler.
fn agac(doc: &Document, bas: Vec<Object>, alt: &[&[u8]], v: &mut HashSet<ObjectId>) {
    let mut sira = bas;
    while let Some(o) = sira.pop() {
        let o = match o {
            Object::Reference(id) if v.insert(id) => doc.get_object(id).ok().cloned(),
            Object::Reference(_) => None,
            o => Some(o),
        };
        match o {
            Some(Object::Array(a)) => sira.extend(a),
            Some(Object::Dictionary(d)) => sira.extend(alt.iter().filter_map(|k| d.get(k).ok().cloned())),
            _ => {}
        }
    }
}

impl Belge {
    /// `secim` sayfalarını yalnız kendi kullandıklarıyla bırakır. `false`: bir bölümü güvenle
    /// ayıklanamadı, öbür sayfaların içeriği de yeni dosyaya geçebilir.
    pub fn ayikla(&mut self, secim: &[usize]) -> bool {
        genis_yiginda(|| Ok(self.ayikla_ic(secim))).unwrap_or(false)
    }

    fn ayikla_ic(&mut self, secim: &[usize]) -> bool {
        self.yasaklari_bul();
        let mut bellek = HashMap::new();
        let mut temiz = true;
        for i in secim {
            let mut s = self.sayfalar[*i].1.clone();
            // Hazırlayan programın özel verisi bazen belgenin tamamını taşır.
            for k in [b"PieceInfo".as_slice(), b"B", b"DPart"] {
                s.remove(k);
            }
            let notlar = dizi(&s, b"Annots", &self.doc).to_vec();
            if let Some(l) = sozluk(&s, b"Resources", &self.doc) {
                match self.sayfa_adlari(&s, &notlar, l, &mut bellek) {
                    Some(a) => {
                        let y = eksilt(l, &a, &self.doc);
                        s.set("Resources", y);
                    }
                    None => temiz = false,
                }
            }
            if !notlar.is_empty() {
                s.set("Annots", self.notlari_duzle(notlar));
            }
            self.sayfalar[*i].1 = s;
        }

        // Kendi listesi olanlar da aynı ortak listeyi gösteriyor olabilir. Her tur bir kat içeri iner.
        let (mut bakilan, mut kuskulu) = (HashSet::new(), HashSet::new());
        loop {
            let Ok(hepsi) = self.ulasilan(secim) else { return false };
            let yeni: Vec<ObjectId> = hepsi.iter().copied().filter(|id| bakilan.insert(*id)).collect();
            if yeni.is_empty() {
                return temiz && hepsi.is_disjoint(&kuskulu.into_iter().collect());
            }
            let mut degisen = BTreeMap::new();
            for id in yeni {
                let o = &self.doc.objects[&id];
                let (Object::Dictionary(d) | Object::Stream(Stream { dict: d, .. })) = o else { continue };
                let liste = sozluk(d, b"Resources", &self.doc).filter(|_| o.as_stream().is_ok() || d.has(b"CharProcs"));
                let mut y = None;
                if let Some(l) = liste {
                    let mut g = self.gezgin(l, &mut bellek);
                    match o {
                        Object::Stream(_) => g.sira.push(Icerik { id, kapsam: l, miras: true }),
                        _ => {
                            for (_, o) in sozluk(d, b"CharProcs", &self.doc).into_iter().flatten() {
                                g.akis(o, l);
                            }
                        }
                    }
                    match g.bitir() {
                        Some(a) => y = Some(eksilt(l, &a, &self.doc)),
                        None => {
                            kuskulu.insert(id);
                        }
                    }
                }
                if y.is_some() || d.has(b"PieceInfo") {
                    degisen.insert(id, y);
                }
            }
            for (id, y) in degisen {
                if let Some(Object::Dictionary(d) | Object::Stream(Stream { dict: d, .. })) = self.doc.objects.get_mut(&id) {
                    d.remove(b"PieceInfo");
                    if let Some(y) = y {
                        d.set("Resources", y);
                    }
                }
            }
        }
    }

    fn gezgin<'a>(&'a self, kok: &'a Dictionary, bellek: &'a mut HashMap<ObjectId, Option<Rc<Adlar>>>) -> Gezgin<'a> {
        Gezgin { doc: &self.doc, bellek, kok, adlar: Adlar::default(), sira: vec![], gorulen: HashSet::new() }
    }

    fn sayfa_adlari(
        &self,
        s: &Dictionary,
        notlar: &[Object],
        liste: &Dictionary,
        bellek: &mut HashMap<ObjectId, Option<Rc<Adlar>>>,
    ) -> Option<Adlar> {
        let doc = &self.doc;
        let mut icerik = vec![];
        let tek = s.get(b"Contents").map(std::slice::from_ref).unwrap_or_default();
        let parcalar = match dizi(s, b"Contents", doc) {
            [] => tek,
            a => a,
        };
        for p in parcalar {
            // Bir işlem iki parçaya bölünmüş olabilir; hepsi birlikte okunur.
            if let Ok((_, Object::Stream(p))) = doc.dereference(p) {
                icerik.extend(ac(p, doc)?);
                icerik.push(b'\n');
            }
        }
        let mut g = self.gezgin(liste, bellek);
        g.isle(&adlari_bul(&icerik)?, liste, true);
        // Notların görünümü de listesizse sayfanınkini kullanır.
        for n in notlar {
            let Ok((_, Object::Dictionary(n))) = doc.dereference(n) else { continue };
            for (_, o) in [b"AP".as_slice(), b"MK"].iter().filter_map(|k| sozluk(n, k, doc)).flatten() {
                g.akis(o, liste);
                if let Ok((_, Object::Dictionary(d))) = doc.dereference(o) {
                    d.iter().for_each(|(_, o)| g.akis(o, liste));
                }
            }
        }
        g.bitir()
    }

    fn notlari_duzle(&mut self, mut notlar: Vec<Object>) -> Vec<Object> {
        for n in &mut notlar {
            match n {
                Object::Dictionary(d) => alani_duzle(d, &self.doc),
                Object::Reference(id) => {
                    if let Ok(Object::Dictionary(d)) = self.doc.get_object(*id) {
                        let mut d = d.clone();
                        alani_duzle(&mut d, &self.doc);
                        self.doc.objects.insert(*id, Object::Dictionary(d));
                    }
                }
                _ => {}
            }
        }
        notlar
    }

    /// Alınmayan sayfaların notları, form alanları ve erişilebilirlik metni izlenmez.
    fn yasaklari_bul(&mut self) {
        let doc = &self.doc;
        let mut alanlar = vec![];
        let mut v = HashSet::new();
        for (_, s) in &self.sayfalar {
            for n in dizi(s, b"Annots", doc) {
                v.extend(n.as_reference());
                if let Ok((_, Object::Dictionary(d))) = doc.dereference(n) {
                    if d.get(b"Subtype").and_then(Object::as_name).is_ok_and(|t| t == b"Widget") {
                        alanlar.extend(d.get(b"Parent").ok().cloned());
                    }
                }
            }
        }
        if let Ok(k) = doc.catalog() {
            alanlar.extend(sozluk(k, b"AcroForm", doc).map(|f| dizi(f, b"Fields", doc).to_vec().into()));
            agac(doc, k.get(b"StructTreeRoot").ok().cloned().into_iter().collect(), &[b"K"], &mut v);
        }
        let mut alan = HashSet::new();
        agac(doc, alanlar, &[b"Kids", b"Parent"], &mut alan);
        v.extend(alan);
        self.yasak = v;
    }
}

#[cfg(test)]
mod tests {
    use super::super::kaynak::testler::Alan;
    use super::super::pdf::Yapici;
    use super::*;
    use lopdf::dictionary;
    use std::path::Path;

    fn adlar(s: &[u8], t: usize) -> Option<Vec<String>> {
        let mut v: Vec<String> = adlari_bul(s)?[t].iter().map(|a| String::from_utf8_lossy(a).into_owned()).collect();
        v.sort();
        Some(v)
    }

    #[test]
    fn icerikteki_adlar() {
        let s = b"q /G1 gs 1 0 0 rg/Im#31 Do Q % /Yok Do\nBT /F1 12 Tf (\\) /Im9 Do (ic)) Tj <41 42> Tj [(a) -3.5 (b)]TJ ET\n\
            /OC /MC0 BDC /Span <</ActualText (x) /E /Y>> BDC EMC EMC /CS0 cs 0.5 /P1 scn /Sh1 sh";
        for (t, v) in [(XOBJECT, "Im1"), (FONT, "F1"), (EXTGSTATE, "G1"), (COLORSPACE, "CS0"), (PATTERN, "P1"), (SHADING, "Sh1")] {
            assert_eq!(adlar(s, t).unwrap(), [v]);
        }
        assert!(adlar(s, PROPERTIES).unwrap().contains(&"MC0".to_string()));
        // Gömülü resmin verisi işlem sanılmaz; içindeki sahte EI ya durdurur ya zararsızdır.
        let r = |veri: &[u8]| [b"/A Do BI /W 1 /CS /C1 ID ".as_slice(), veri, b" EI Q /B Do"].concat();
        assert_eq!(adlar(&r(b"\x01(<\xff{"), XOBJECT).unwrap(), ["A", "B"]);
        assert_eq!(adlar(&r(b"xx"), COLORSPACE).unwrap(), ["C1", "CS", "W"]);
        assert!(adlari_bul(&r(b"\x01 EI \x02{")).is_none());
        // Boşluksuz biten resim sonrakine kadar atlanır, aradaki adlar yine sayılır.
        assert_eq!(adlar(b"BI ID xEI /K Do BI ID y EI", XOBJECT).unwrap(), ["K"]);
        for s in [b"(acik".as_slice(), b"/A Do >>", b"1 0 0rg", b"/A Bilinmez", b"<< /A Do", b"BI /W 1", b"BI ID x", b"<4g>"] {
            assert!(adlari_bul(s).is_none(), "{}", String::from_utf8_lossy(s));
        }
    }

    fn resim(d: &mut Document, iz: &str) -> Object {
        d.add_object(Stream::new(
            dictionary! { "Type" => "XObject", "Subtype" => "Image", "Width" => iz.len() as i64, "Height" => 1, "ColorSpace" => "DeviceGray", "BitsPerComponent" => 8 },
            iz.as_bytes().to_vec(),
        )).into()
    }

    /// İki sayfa tek kaynak listesini paylaşır; `ic` ilk sayfanın içeriği.
    fn ortak(a: &Alan, ic: Stream) -> Belge {
        let mut d = Document::with_version("1.5");
        let (agac, liste) = (d.new_object_id(), d.new_object_id());
        let [s1, s2, alan, w1, w2, gizli] = [(); 6].map(|_| d.new_object_id());
        let mut x = Dictionary::new();
        for ad in ["Bir", "Iki", "Mirasli", "Ortakli", "Desende", "Harfte", "Notta"] {
            let r = resim(&mut d, &format!("RESIM-{ad}"));
            x.set(ad, r);
        }
        let mut form = |ic: &str, oz: bool| -> Object {
            let mut s = dictionary! { "Subtype" => "Form", "BBox" => vec![0.into(), 0.into(), 9.into(), 9.into()], "PieceInfo" => Object::string_literal("OZELVERI") };
            if oz {
                s.set("Resources", liste);
            }
            d.add_object(Stream::new(s, ic.as_bytes().to_vec())).into()
        };
        x.set("FormMirasli", form("/Mirasli Do", false));
        x.set("FormOrtakli", form("/Ortakli Do", true));
        let desen = form("/Desende Do", false);
        let harf = form("5 0 d0 /Harfte Do", false);
        let gorunum = form("/Notta Do", false);
        d.objects.insert(liste, dictionary! {
            "XObject" => x, "Pattern" => dictionary! { "P1" => desen },
            "Font" => dictionary! { "T3" => dictionary! { "Subtype" => "Type3", "CharProcs" => dictionary! { "a" => harf } } },
        }.into());
        let ic1 = d.add_object(ic);
        let ic2 = d.add_object(Stream::new(dictionary! {}, b"/Iki Do (METIN-Iki) Tj".to_vec()));
        d.objects.insert(alan, dictionary! {
            "FT" => "Tx", "V" => Object::string_literal("ALAN-DEGERI"), "Kids" => vec![w1.into(), w2.into(), gizli.into()],
        }.into());
        d.objects.insert(gizli, dictionary! { "Parent" => alan, "V" => Object::string_literal("ALAN-Gizli") }.into());
        d.objects.insert(w1, dictionary! { "Subtype" => "Widget", "Parent" => alan, "AP" => dictionary! { "N" => gorunum }, "A" => dictionary! { "S" => "Hide", "T" => gizli } }.into());
        d.objects.insert(w2, dictionary! { "Subtype" => "Widget", "Parent" => alan, "Contents" => Object::string_literal("NOT-Iki") }.into());
        for (s, ic, w) in [(s1, ic1, w1), (s2, ic2, w2)] {
            d.objects.insert(s, dictionary! { "Type" => "Page", "Parent" => agac, "Contents" => ic, "Annots" => vec![w.into()] }.into());
        }
        d.objects.insert(agac, dictionary! {
            "Type" => "Pages", "Count" => 2, "Kids" => vec![s1.into(), s2.into()], "Resources" => liste,
            "MediaBox" => vec![0.into(), 0.into(), 99.into(), 99.into()],
        }.into());
        let k = d.add_object(dictionary! { "Type" => "Catalog", "Pages" => agac, "AcroForm" => dictionary! { "Fields" => vec![alan.into()] } });
        d.trailer.set("Root", k);
        let y = a.0.join("x.pdf");
        d.save(&y).unwrap();
        Belge::ac(&y).unwrap()
    }

    fn yaz(b: &Belge, secim: &[usize], hedef: &Path) -> String {
        let mut y = Yapici::yeni();
        y.ekle(b, secim).unwrap();
        y.yaz(hedef).unwrap();
        String::from_utf8_lossy(&std::fs::read(hedef).unwrap()).into_owned()
    }

    #[test]
    fn obur_sayfanin_resmi_ve_form_degeri_gecmez() {
        let a = Alan::yeni("ayikla");
        let ic = b"/Bir Do /FormMirasli Do /FormOrtakli Do /P1 scn /T3 9 Tf (a) Tj".to_vec();
        let mut sikisik = Stream::new(dictionary! {}, [ic.clone(), vec![b' '; 500]].concat());
        sikisik.compress().unwrap();
        assert!(sikisik.dict.has(b"Filter"));
        for ic in [Stream::new(dictionary! {}, ic), sikisik] {
            let mut b = ortak(&a, ic);
            assert!(yaz(&b, &[0], &a.0.join("once.pdf")).contains("RESIM-Iki"), "test sızıntıyı göstermiyor");
            assert!(b.ayikla(&[0]));
            let ham = yaz(&b, &[0], &a.0.join("bir.pdf"));
            for ad in ["Bir", "Mirasli", "Ortakli", "Desende", "Harfte", "Notta"] {
                assert!(ham.contains(&format!("RESIM-{ad}")), "{ad}");
            }
            assert!(ham.contains("ALAN-DEGERI"));
            for iz in ["RESIM-Iki", "METIN-Iki", "NOT-Iki", "ALAN-Gizli", "OZELVERI"] {
                assert!(!ham.contains(iz), "{iz}");
            }
        }
    }

    #[test]
    fn bolmede_her_dosya_kendi_resmini_tasir() {
        let a = Alan::yeni("ayiklabol");
        let mut b = ortak(&a, Stream::new(dictionary! {}, b"/Bir Do".to_vec()));
        assert!(b.ayikla(&[0, 1]));
        let (bir, iki) = (yaz(&b, &[0], &a.0.join("1.pdf")), yaz(&b, &[1], &a.0.join("2.pdf")));
        assert!(bir.contains("RESIM-Bir") && !bir.contains("RESIM-Iki"));
        assert!(iki.contains("RESIM-Iki") && !iki.contains("RESIM-Bir"));
    }

    #[test]
    fn okunamayan_icerik_eksiltilmez_ve_bildirilir() {
        let a = Alan::yeni("ayiklama");
        let mut kesik = Stream::new(dictionary! {}, [b"/Bir Do ".to_vec(), vec![b' '; 500], b"/Mirasli Do".to_vec()].concat());
        kesik.compress().unwrap();
        let n = kesik.content.len() - 6;
        kesik.set_content(kesik.content[..n].to_vec());
        for ic in [Stream::new(dictionary! {}, b"/Bir Do ??".to_vec()), kesik, Stream::new(dictionary! { "Filter" => "LZWDecode" }, b"x".to_vec())] {
            let mut b = ortak(&a, ic);
            assert!(!b.ayikla(&[0]));
            let ham = yaz(&b, &[0], &a.0.join("h.pdf"));
            assert!(ham.contains("RESIM-Bir") && ham.contains("RESIM-Mirasli"));
        }
    }

    #[test]
    fn cok_buyuk_flate_akisi_reddedilir() {
        use std::io::Write;
        let mut enc = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
        let sifir = vec![0u8; 1024 * 1024];
        for _ in 0..34 {
            enc.write_all(&sifir).unwrap();
        }
        let sikisik = enc.finish().unwrap();
        let doc = Document::with_version("1.4");
        let akis = Stream::new(dictionary! { "Filter" => "FlateDecode" }, sikisik);
        assert!(ac(&akis, &doc).is_none());
    }
}
