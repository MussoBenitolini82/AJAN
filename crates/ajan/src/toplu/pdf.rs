//! PDF birleştirme, sayfa ayırma ve bölme.
//!
//! `lopdf` okuyamadığı nesneyi sessizce atlar; eksik sayfa üretmemek için burada ayrıca denetlenir
//! ve kuşkulu dosyada iş durur.
use lopdf::xref::{XrefEntry, XrefType};
use lopdf::{Dictionary, Document, Object, ObjectId, ObjectStream, Reader};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io::Write;
use std::path::Path;

/// Birleştirme bellekte yapılır.
pub const EN_BUYUK: u64 = 1 << 30;

const BOZUK: &str = "bozuk ya da desteklenmeyen bir PDF";

pub struct Belge {
    pub(super) doc: Document,
    /// Miras alınan özellikleri içine yazılmış sayfalar.
    pub(super) sayfalar: Vec<(ObjectId, Dictionary)>,
    /// Sayfa ağacının düğümleri ve katalog: kopyalanmaz.
    agac: HashSet<ObjectId>,
    /// Yalnız seçilen sayfanınsa alınacak notlar, hiç alınmayacak form alanları (`ayikla` doldurur).
    pub(super) yasak: HashSet<ObjectId>,
    /// Form, yer imi gibi sonuca taşınmayan bir şey var mı?
    pub eksilen: bool,
}

/// Çok iç içe dosya yığını taşırmasın, `lopdf` içindeki panik Ajan'ı düşürmesin.
pub(super) fn genis_yiginda<T: Send>(is: impl FnOnce() -> Result<T, String> + Send) -> Result<T, String> {
    std::thread::scope(|s| {
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn_scoped(s, is)
            .map_err(|e| e.to_string())?
            .join()
            .unwrap_or_else(|_| Err(BOZUK.into()))
    })
}

fn bul(b: &[u8], aranan: &[u8]) -> Option<usize> {
    b.windows(aranan.len()).position(|w| w == aranan)
}

impl Belge {
    pub fn ac(yol: &Path) -> Result<Self, String> {
        let b = std::fs::read(yol).map_err(|e| format!("okunamadı: {e}"))?;
        genis_yiginda(|| Self::coz(&b))
    }

    pub fn sayfa_sayisi(&self) -> usize {
        self.sayfalar.len()
    }

    fn coz(b: &[u8]) -> Result<Self, String> {
        let bas = bul(b, b"%PDF-").ok_or("PDF değil")?;
        let b = &b[bas..];
        let sifreli = || "şifreli ya da korumalı; önce şifresini kaldır".to_string();
        let doc = Document::load_mem(b).map_err(|_| if bul(b, b"/Encrypt").is_some() { sifreli() } else { BOZUK.into() })?;
        // Boş parolayla açılan (yalnız kısıtlı) dosyayı lopdf kendisi çözer; kısıtlaması yine de vardır.
        if doc.encryption_state.is_some() || doc.trailer.has(b"Encrypt") {
            return Err(sifreli());
        }
        let doc = son_surumler(doc, b)?;
        if doc.objects.values().any(cok_derin) {
            return Err(BOZUK.into());
        }
        akislari_denetle(&doc, b)?;

        let kok = doc.trailer.get(b"Root").and_then(Object::as_reference).map_err(|_| BOZUK)?;
        let katalog = doc.get_dictionary(kok).map_err(|_| BOZUK)?;
        let mut belge = Belge { sayfalar: vec![], agac: HashSet::from([kok]), yasak: HashSet::new(), eksilen: false, doc: Document::new() };
        belge.eksilen = [b"AcroForm".as_slice(), b"Outlines", b"Names", b"Dests"].iter().any(|k| katalog.has(k));
        let agac = katalog.get(b"Pages").and_then(Object::as_reference).map_err(|_| BOZUK)?;
        sayfalari_topla(&doc, agac, &Dictionary::new(), &mut belge, 0)?;
        belge.doc = doc;
        if belge.sayfalar.is_empty() {
            return Err("içinde sayfa yok".into());
        }
        // Eksik nesne varsa kullanıcıya sormadan önce ortaya çıksın.
        belge.ulasilan(&(0..belge.sayfalar.len()).collect::<Vec<_>>())?;
        Ok(belge)
    }

    fn katman(&self) -> Option<&Dictionary> {
        let k = self.doc.catalog().ok()?.get_deref(b"OCProperties", &self.doc).ok()?;
        k.as_dict().ok()
    }

    /// Seçilen sayfaların kullandığı bütün nesneler. Başka sayfaya giden bağlantı izlenmez.
    pub(super) fn ulasilan(&self, secim: &[usize]) -> Result<BTreeSet<ObjectId>, String> {
        let mut disari: HashSet<ObjectId> = self.sayfalar.iter().map(|s| s.0).chain(self.yasak.iter().copied()).collect();
        if !self.yasak.is_empty() {
            for i in secim {
                for n in self.sayfalar[*i].1.get_deref(b"Annots", &self.doc).and_then(Object::as_array).into_iter().flatten() {
                    n.as_reference().inspect(|id| {
                        disari.remove(id);
                    }).ok();
                }
            }
        }
        let mut sira: Vec<&Object> = secim.iter().flat_map(|i| self.sayfalar[*i].1.iter().map(|(_, o)| o)).collect();
        sira.extend(self.katman().into_iter().flat_map(|k| k.iter().map(|(_, o)| o)));
        let mut v = BTreeSet::new();
        while let Some(o) = sira.pop() {
            match o {
                Object::Array(a) => sira.extend(a),
                Object::Dictionary(d) => sira.extend(d.iter().map(|x| x.1)),
                Object::Stream(s) => sira.extend(s.dict.iter().map(|x| x.1)),
                Object::Reference(id) if !disari.contains(id) && !self.agac.contains(id) && !v.contains(id) => {
                    match self.doc.objects.get(id) {
                        Some(o) => {
                            v.insert(*id);
                            sira.push(o);
                        }
                        // Tabloda yeri olan nesne okunamamış. Tabloda olmayan ise PDF kuralına göre boştur.
                        None => match self.doc.reference_table.get(id.0) {
                            Some(XrefEntry::Normal { offset: 1.., .. } | XrefEntry::Compressed { .. }) => {
                                return Err(format!("{BOZUK} ({}. nesnesi okunamıyor)", id.0));
                            }
                            _ => {}
                        },
                    }
                }
                _ => {}
            }
        }
        Ok(v)
    }
}

/// Kopyalama, yazma ve bellekten silme özyinelidir; binlerce kat iç içe nesne yığını taşırırdı.
fn cok_derin(o: &Object) -> bool {
    let mut sira = vec![(o, 0)];
    while let Some((o, n)) = sira.pop() {
        if n > 200 {
            return true;
        }
        match o {
            Object::Array(a) => sira.extend(a.iter().map(|x| (x, n + 1))),
            Object::Dictionary(d) => sira.extend(d.iter().map(|x| (x.1, n + 1))),
            Object::Stream(s) => sira.extend(s.dict.iter().map(|x| (x.1, n + 1))),
            _ => {}
        }
    }
    false
}

/// Aynı nesnenin birden çok sıkıştırılmış sürümü varsa lopdf en eskisini tutar; tabloda yazan sürüm konur.
fn son_surumler(mut doc: Document, b: &[u8]) -> Result<Document, String> {
    let kutular: BTreeMap<u32, BTreeMap<ObjectId, Object>> = doc
        .objects
        .iter()
        .filter_map(|(id, o)| {
            let s = o.as_stream().ok().filter(|s| s.dict.has_type(b"ObjStm"))?;
            Some((id.0, ObjectStream::new(&mut s.clone()).ok()?.objects))
        })
        .collect();
    let mut duz = vec![];
    for id in kutular.values().flat_map(|k| k.keys()).copied().collect::<BTreeSet<_>>() {
        match doc.reference_table.get(id.0) {
            Some(XrefEntry::Compressed { container, .. }) => {
                match kutular.get(container).and_then(|k| k.get(&id)) {
                    Some(o) => doc.objects.insert(id, o.clone()),
                    None => doc.objects.remove(&id),
                };
            }
            Some(XrefEntry::Normal { generation, .. }) => duz.push((id.0, *generation)),
            _ => {
                doc.objects.remove(&id);
            }
        }
    }
    if duz.is_empty() {
        return Ok(doc);
    }
    // Sonradan düz yazılmış nesne okunamadıysa yerine eski sürümü geçmiş olabilir.
    let r = Reader { buffer: b, document: doc };
    let olmayan: Vec<ObjectId> = duz.into_iter().filter(|id| r.get_object(*id, &mut HashSet::new()).is_err()).collect();
    let mut doc = r.document;
    for id in olmayan {
        doc.objects.remove(&id);
    }
    Ok(doc)
}

/// Uzunluğu yanlış yazılmış akış lopdf'ten ya boş ya da akışsız sözlük olarak gelir: içerik kaybı.
fn akislari_denetle(doc: &Document, b: &[u8]) -> Result<(), String> {
    for (id, o) in &doc.objects {
        let bozuk = match o {
            Object::Stream(s) => s.content.is_empty() && !matches!(s.dict.get_deref(b"Length", doc), Ok(Object::Integer(0))),
            Object::Dictionary(d) if d.has(b"Length") => match doc.reference_table.get(id.0) {
                Some(XrefEntry::Normal { offset, .. }) => {
                    let g = b.get(*offset as usize..).unwrap_or_default();
                    let son = bul(g, b"endobj").unwrap_or(g.len());
                    bul(&g[..son], b"stream").is_some()
                }
                _ => false,
            },
            _ => false,
        };
        if bozuk {
            return Err(format!("{BOZUK} ({}. nesnesinin içeriği okunamıyor)", id.0));
        }
    }
    Ok(())
}

const MIRAS: [&[u8]; 4] = [b"Resources", b"MediaBox", b"CropBox", b"Rotate"];

fn sayfalari_topla(doc: &Document, id: ObjectId, miras: &Dictionary, belge: &mut Belge, derinlik: u32) -> Result<(), String> {
    let d = doc.get_dictionary(id).map_err(|_| format!("{BOZUK} (sayfa ağacı eksik)"))?;
    if d.has(b"Kids") {
        // Aynı düğüme ikinci kez gelmek döngüdür.
        if derinlik > 200 || !belge.agac.insert(id) {
            return Err(format!("{BOZUK} (sayfa ağacı döngüsel)"));
        }
        let mut miras = miras.clone();
        for k in MIRAS {
            if let Ok(o) = d.get(k) {
                miras.set(k, o.clone());
            }
        }
        let cocuk = d.get_deref(b"Kids", doc).and_then(Object::as_array).map_err(|_| BOZUK)?;
        for c in cocuk {
            let c = c.as_reference().map_err(|_| format!("{BOZUK} (sayfa ağacı eksik)"))?;
            sayfalari_topla(doc, c, &miras, belge, derinlik + 1)?;
        }
        return Ok(());
    }
    let mut s = d.clone();
    s.remove(b"Parent");
    for k in MIRAS {
        if let (false, Ok(o)) = (s.has(k), miras.get(k)) {
            s.set(k, o.clone());
        }
    }
    belge.sayfalar.push((id, s));
    Ok(())
}

/// Birden çok belgenin sayfalarını tek belgede toplar.
pub struct Yapici {
    doc: Document,
    kok: ObjectId,
    sayfalar: Vec<Object>,
    katman: [Vec<Object>; 3],
}

impl Yapici {
    pub fn yeni() -> Self {
        let mut doc = Document::new();
        doc.reference_table.cross_reference_type = XrefType::CrossReferenceTable;
        let kok = doc.new_object_id();
        Self { doc, kok, sayfalar: vec![], katman: Default::default() }
    }

    pub fn ekle(&mut self, b: &Belge, secim: &[usize]) -> Result<(), String> {
        let surum = |s: &str| s.trim().get(..3).filter(|s| s.as_bytes()[1] == b'.').map(String::from);
        let ic = b.doc.catalog().ok().and_then(|k| k.get(b"Version").ok()?.as_name().ok()).and_then(|v| surum(&String::from_utf8_lossy(v)));
        for v in [surum(&b.doc.version), ic].into_iter().flatten() {
            if v > self.doc.version {
                self.doc.version = v;
            }
        }
        let mut esle: BTreeMap<ObjectId, ObjectId> = b.ulasilan(secim)?.into_iter().map(|id| (id, self.doc.new_object_id())).collect();
        let yeni: Vec<ObjectId> = secim.iter().map(|_| self.doc.new_object_id()).collect();
        // Bağlantılar, alınan sayfaya gidiyorsa çalışmaya devam eder.
        let tasinan: Vec<ObjectId> = esle.keys().copied().collect();
        for (i, y) in secim.iter().zip(&yeni) {
            esle.entry(b.sayfalar[*i].0).or_insert(*y);
        }
        for id in tasinan {
            self.doc.objects.insert(esle[&id], cevir(&b.doc.objects[&id], &esle));
        }
        for (i, y) in secim.iter().zip(yeni) {
            let mut s = sozluk_cevir(&b.sayfalar[*i].1, &esle);
            s.set("Type", Object::Name(b"Page".to_vec()));
            s.set("Parent", Object::Reference(self.kok));
            self.doc.objects.insert(y, Object::Dictionary(s));
            self.sayfalar.push(Object::Reference(y));
        }
        self.katmanlari_ekle(b, &esle);
        Ok(())
    }

    /// Katman ayarı taşınmazsa belgede gizli duran katmanlar görünür olurdu.
    fn katmanlari_ekle(&mut self, b: &Belge, esle: &BTreeMap<ObjectId, ObjectId>) {
        let Some(k) = b.katman() else { return };
        let dizi = |d: Option<&Dictionary>, ad: &[u8]| {
            d.and_then(|d| d.get_deref(ad, &b.doc).ok()?.as_array().ok().cloned()).unwrap_or_default()
        };
        let d = k.get_deref(b"D", &b.doc).and_then(Object::as_dict).ok();
        let hepsi = dizi(Some(k), b"OCGs");
        let kapali = match d.and_then(|d| d.get(b"BaseState").ok()?.as_name().ok()) {
            Some(b"OFF") => {
                let acik = dizi(d, b"ON");
                hepsi.iter().filter(|o| !acik.contains(o)).cloned().collect()
            }
            _ => dizi(d, b"OFF"),
        };
        for (hedef, kaynak) in self.katman.iter_mut().zip([hepsi, kapali, dizi(d, b"Order")]) {
            hedef.extend(kaynak.iter().map(|o| cevir(o, esle)));
        }
    }

    /// Yazar, yeniden açar, sayfa sayısını ve içerikleri karşılaştırır.
    pub fn yaz(mut self, yol: &Path) -> Result<(), String> {
        let n = self.sayfalar.len();
        let mut agac = Dictionary::new();
        agac.set("Type", Object::Name(b"Pages".to_vec()));
        agac.set("Count", n as i64);
        agac.set("Kids", self.sayfalar);
        self.doc.objects.insert(self.kok, Object::Dictionary(agac));
        let mut katalog = Dictionary::new();
        katalog.set("Type", Object::Name(b"Catalog".to_vec()));
        katalog.set("Pages", Object::Reference(self.kok));
        let [hepsi, kapali, duzen] = self.katman;
        if !hepsi.is_empty() {
            let (mut d, mut k) = (Dictionary::new(), Dictionary::new());
            d.set("OFF", kapali);
            d.set("Order", duzen);
            k.set("OCGs", hepsi);
            k.set("D", d);
            katalog.set("OCProperties", k);
        }
        let k = self.doc.add_object(katalog);
        self.doc.trailer.set("Root", Object::Reference(k));

        let hata = |e: std::io::Error| format!("yazılamadı: {e}");
        let mut f = std::io::BufWriter::new(std::fs::File::create(yol).map_err(hata)?);
        self.doc.save_to(&mut f).map_err(hata)?;
        f.flush().map_err(hata)?;
        f.into_inner().map_err(|e| hata(e.into_error()))?.sync_all().map_err(hata)?;

        let doc = &self.doc;
        let b = std::fs::read(yol).map_err(hata)?;
        genis_yiginda(|| {
            let t = Belge::coz(&b).map_err(|e| format!("oluşan PDF doğrulanamadı: {e}"))?;
            let ayni = t.sayfalar.len() == n
                && t.doc.objects.len() == doc.objects.len()
                && doc.objects.iter().all(|(id, o)| match (o, t.doc.objects.get(id)) {
                    (Object::Stream(x), Some(Object::Stream(y))) => x.content == y.content,
                    (Object::Stream(_), _) | (_, None) => false,
                    _ => true,
                });
            ayni.then_some(()).ok_or_else(|| "oluşan PDF doğrulanamadı".to_string())
        })
    }
}

fn cevir(o: &Object, esle: &BTreeMap<ObjectId, ObjectId>) -> Object {
    match o {
        Object::Reference(id) => esle.get(id).map_or(Object::Null, |y| Object::Reference(*y)),
        Object::Array(a) => Object::Array(a.iter().map(|x| cevir(x, esle)).collect()),
        Object::Dictionary(d) => Object::Dictionary(sozluk_cevir(d, esle)),
        Object::Stream(s) => {
            let mut y = s.clone();
            y.dict = sozluk_cevir(&s.dict, esle);
            // Uzunluk başka nesnede yazıyor olabilir.
            y.dict.set("Length", s.content.len() as i64);
            Object::Stream(y)
        }
        _ => o.clone(),
    }
}

fn sozluk_cevir(d: &Dictionary, esle: &BTreeMap<ObjectId, ObjectId>) -> Dictionary {
    let mut y = Dictionary::new();
    for (k, o) in d.iter() {
        match cevir(o, esle) {
            Object::Null => {}
            o => y.set(k.clone(), o),
        }
    }
    y
}

/// "3-7, 9, 12-" -> sıfırdan başlayan sayfa sıraları
pub fn aralik(s: &str, toplam: usize) -> Result<Vec<usize>, String> {
    let hata = || format!("`{s}` sayfa aralığı değil. Örnek: 3-7 ya da 1,4,8-");
    let mut v = vec![];
    for p in s.split(',').map(str::trim) {
        let sayi = |x: &str| x.trim().parse::<usize>().map_err(|_| hata());
        let (a, b) = match p.split_once(['-', '–']) {
            Some((a, "")) => (sayi(a)?, toplam),
            Some((a, b)) => (sayi(a)?, sayi(b)?),
            None => (sayi(p)?, sayi(p)?),
        };
        if a == 0 || a > b {
            return Err(hata());
        }
        if b > toplam {
            return Err(format!("PDF {toplam} sayfa; {b}. sayfa yok."));
        }
        v.extend(a - 1..b);
    }
    Ok(v)
}

#[cfg(test)]
pub mod tests {
    use super::super::kaynak::testler::Alan;
    use super::*;
    use lopdf::{dictionary, Stream};
    use std::path::PathBuf;

    /// Özellikleri iki kat üstten miras alan sayfalar; `sikisik` ise nesne akışı da kullanılır.
    pub fn pdf(a: &Alan, ad: &str, metinler: &[&str]) -> PathBuf {
        let mut d = Document::with_version("1.4");
        let kok = d.new_object_id();
        let orta = d.new_object_id();
        let yazi = d.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica" });
        let kaynak = d.add_object(dictionary! { "Font" => dictionary! { "F1" => yazi } });
        let sayfa: Vec<ObjectId> = metinler.iter().map(|_| d.new_object_id()).collect();
        for (i, m) in metinler.iter().enumerate() {
            let ic = d.add_object(Stream::new(dictionary! {}, format!("BT /F1 24 Tf 20 100 Td ({m}) Tj ET").into_bytes()));
            // Son sayfaya giden bağlantı.
            let bag = d.add_object(dictionary! {
                "Type" => "Annot", "Subtype" => "Link", "P" => sayfa[i],
                "Rect" => vec![0.into(), 0.into(), 9.5.into(), 9.into()],
                "Dest" => vec![Object::Reference(*sayfa.last().unwrap()), "Fit".into()],
            });
            d.objects.insert(sayfa[i], dictionary! {
                "Type" => "Page", "Parent" => orta, "Contents" => ic, "Annots" => vec![bag.into()],
            }.into());
        }
        let n = metinler.len() as i64;
        d.objects.insert(orta, dictionary! {
            "Type" => "Pages", "Parent" => kok, "Count" => n, "Rotate" => 90,
            "Kids" => sayfa.into_iter().map(Object::Reference).collect::<Vec<_>>(),
        }.into());
        d.objects.insert(kok, dictionary! {
            "Type" => "Pages", "Count" => n, "Kids" => vec![orta.into()], "Resources" => kaynak,
            "MediaBox" => vec![0.into(), 0.into(), 300.into(), 200.into()],
        }.into());
        let k = d.add_object(dictionary! { "Type" => "Catalog", "Pages" => kok });
        d.trailer.set("Root", k);
        let y = a.0.join(ad);
        d.save(&y).unwrap();
        y
    }

    pub fn metin(yol: &Path) -> Vec<String> {
        let d = Document::load(yol).unwrap();
        (1..=d.get_pages().len() as u32).map(|i| d.extract_text(&[i]).unwrap().trim().to_string()).collect()
    }

    fn birlestir(yollar: &[PathBuf], hedef: &Path) -> Result<(), String> {
        let mut y = Yapici::yeni();
        for p in yollar {
            let b = Belge::ac(p)?;
            y.ekle(&b, &(0..b.sayfa_sayisi()).collect::<Vec<_>>())?;
        }
        y.yaz(hedef)
    }

    #[test]
    fn birlesince_miras_ve_sira_korunur() {
        let a = Alan::yeni("pdf");
        let (x, y) = (pdf(&a, "x.pdf", &["bir", "iki"]), pdf(&a, "y.pdf", &["uc"]));
        let h = a.0.join("son.pdf");
        birlestir(&[x.clone(), y.clone(), x], &h).unwrap();
        assert_eq!(metin(&h), ["bir", "iki", "uc", "bir", "iki"]);
        let d = Document::load(&h).unwrap();
        let sayfalar = d.get_pages();
        for id in sayfalar.values() {
            let s = d.get_dictionary(*id).unwrap();
            assert_eq!(s.get(b"Rotate").unwrap().as_i64().unwrap(), 90);
            assert_eq!(s.get(b"MediaBox").unwrap().as_array().unwrap().len(), 4);
            assert!(d.get_page_fonts(*id).unwrap().contains_key(b"F1".as_slice()));
        }
        // Bağlantı yeni belgedeki doğru sayfaya gider: 1. sayfadan 2.'ye.
        let hedef = |i: u32| d.get_page_annotations(sayfalar[&i]).unwrap()[0].get(b"Dest").unwrap().as_array().unwrap()[0].as_reference().unwrap();
        assert_eq!((hedef(1), hedef(3), hedef(4)), (sayfalar[&2], sayfalar[&3], sayfalar[&5]));
    }

    #[test]
    fn sayfa_ayirma_yalniz_secileni_tasir() {
        let a = Alan::yeni("ayir");
        let b = Belge::ac(&pdf(&a, "x.pdf", &["bir", "iki", "uc", "dort"])).unwrap();
        let mut y = Yapici::yeni();
        y.ekle(&b, &aralik("3,1-2", 4).unwrap()).unwrap();
        let h = a.0.join("h.pdf");
        y.yaz(&h).unwrap();
        assert_eq!(metin(&h), ["uc", "bir", "iki"]);
        let ham = std::fs::read(&h).unwrap();
        assert!(bul(&ham, b"dort").is_none(), "alınmayan sayfanın içeriği dosyada kalmamalı");
        assert_eq!(aralik("2-", 4).unwrap(), [1, 2, 3]);
        for s in ["0", "5", "3-2", "a", "", "1,,2", "-3"] {
            assert!(aralik(s, 4).is_err(), "{s}");
        }
    }

    #[test]
    fn bozuk_ve_sifreli_durdurur() {
        let a = Alan::yeni("bozuk");
        let x = pdf(&a, "x.pdf", &["bir", "iki"]);
        let ham = std::fs::read(&x).unwrap();
        let dene = |b: &[u8]| Belge::ac(&a.yaz("b.pdf", b)).err();
        assert_eq!(dene(b"merhaba").unwrap(), "PDF değil");
        assert!(dene(&ham[..ham.len() / 2]).is_some());
        // Akış uzunluğu yanlış: lopdf sayfayı içeriksiz açar, biz durdururuz.
        let s = String::from_utf8_lossy(&ham).into_owned();
        assert!(s.contains("/Length 34"), "{s}");
        let yanlis: Vec<u8> = {
            let i = bul(&ham, b"/Length 34").unwrap();
            let mut b = ham.clone();
            b[i + 8..i + 10].copy_from_slice(b"99");
            b
        };
        assert!(dene(&yanlis).unwrap().contains("okunamıyor"));
        // Çok iç içe nesne: süreç yığın taşmasıyla düşmesin.
        for (n, acilir) in [(20, true), (2000, false)] {
            let ic = format!("[{}{}]", "[".repeat(n), "]".repeat(n));
            let mut b = b"%PDF-1.4\n".to_vec();
            let mut yer = vec![];
            for (no, g) in ["<</Type/Catalog/Pages 2 0 R>>", "<</Type/Pages/Kids[3 0 R]/Count 1/MediaBox[0 0 9 9]>>", &format!("<</Type/Page/Parent 2 0 R/Ek {ic}>>")].iter().enumerate() {
                yer.push(b.len());
                b.extend(format!("{} 0 obj\n{g}\nendobj\n", no + 1).bytes());
            }
            let bas = b.len();
            b.extend(b"xref\n0 4\n0000000000 65535 f \n");
            yer.iter().for_each(|y| b.extend(format!("{y:010} 00000 n \n").bytes()));
            b.extend(format!("trailer\n<</Size 4/Root 1 0 R>>\nstartxref\n{bas}\n%%EOF").bytes());
            assert_eq!(dene(&b).is_none(), acilir, "{n}: {:?}", dene(&b));
        }
        // Kendi içine dönen sayfa ağacı.
        let mut d = Document::load(&x).unwrap();
        let kok = d.catalog().unwrap().get(b"Pages").unwrap().as_reference().unwrap();
        d.get_dictionary_mut(kok).unwrap().set("Kids", vec![Object::Reference(kok)]);
        d.save(a.0.join("d.pdf")).unwrap();
        assert!(Belge::ac(&a.0.join("d.pdf")).err().unwrap().contains("döngüsel"));

        // Parolasız açılan ama kısıtlı ve parola isteyen dosya.
        for parola in ["", "gizli"] {
            let mut d = Document::load(&x).unwrap();
            let kimlik = Object::string_literal(b"0123456789abcdef".to_vec());
            d.trailer.set("ID", vec![kimlik.clone(), kimlik]);
            let s = lopdf::EncryptionState::try_from(lopdf::EncryptionVersion::V2 {
                document: &d, owner_password: "sahip", user_password: parola, key_length: 128, permissions: lopdf::Permissions::all(),
            }).unwrap();
            d.encrypt(&s).unwrap();
            d.save(a.0.join("s.pdf")).unwrap();
            assert!(Belge::ac(&a.0.join("s.pdf")).err().unwrap().contains("şifreli"), "{parola}");
        }
    }

    /// Kaydedilip sonradan düzenlenmiş dosya: 5 0 R iki nesne akışında da var, geçerli olan ikincisi.
    #[test]
    fn duzenlenmis_dosyanin_son_surumu_alinir() {
        let a = Alan::yeni("surum");
        let mut b: Vec<u8> = b"%PDF-1.5\n".to_vec();
        let mut yer = BTreeMap::new();
        let mut nesne = |b: &mut Vec<u8>, no: u32, govde: &str| {
            yer.insert(no, b.len() as u32);
            b.extend(format!("{no} 0 obj\n{govde}\nendobj\n").bytes());
        };
        let kutu = |ic: &str| format!("<</Type/ObjStm/N 1/First 4/Length {}>>stream\n5 0 {ic}\nendstream", ic.len() + 4);
        nesne(&mut b, 1, "<</Type/Catalog/Pages 2 0 R>>");
        nesne(&mut b, 2, "<</Type/Pages/Kids[3 0 R]/Count 1/MediaBox[0 0 9 9]>>");
        nesne(&mut b, 3, "<</Type/Page/Parent 2 0 R/Resources 5 0 R>>");
        nesne(&mut b, 6, &kutu("<</Eski true>>"));
        nesne(&mut b, 7, &kutu("<</Yeni true>>"));
        let bas = b.len() as u32;
        let mut t: Vec<u8> = vec![0; 7];
        for no in 1..=8u32 {
            match no {
                5 => t.extend([2, 0, 0, 0, 7, 0, 0]),
                8 => t.extend([&[1][..], &bas.to_be_bytes(), &[0, 0]].concat()),
                _ => match yer.get(&no) {
                    Some(y) => t.extend([&[1][..], &y.to_be_bytes(), &[0, 0]].concat()),
                    None => t.extend([0; 7]),
                },
            }
        }
        b.extend(format!("8 0 obj\n<</Type/XRef/Size 9/W[1 4 2]/Root 1 0 R/Length {}>>stream\n", t.len()).bytes());
        b.extend(t);
        b.extend(format!("\nendstream\nendobj\nstartxref\n{bas}\n%%EOF").bytes());
        let x = a.yaz("x.pdf", &b);
        assert!(Document::load(&x).unwrap().get_dictionary((5, 0)).unwrap().has(b"Eski"), "lopdf düzelmiş; son_surumler kaldırılabilir");
        let h = a.0.join("h.pdf");
        birlestir(&[x], &h).unwrap();
        let ham = std::fs::read(&h).unwrap();
        assert!(bul(&ham, b"/Yeni").is_some() && bul(&ham, b"/Eski").is_none());
    }

    #[test]
    fn gizli_katman_gizli_kalir() {
        let a = Alan::yeni("katman");
        let x = pdf(&a, "x.pdf", &["bir"]);
        let mut d = Document::load(&x).unwrap();
        let acik = d.add_object(dictionary! { "Type" => "OCG", "Name" => Object::string_literal("acik") });
        let kapali = d.add_object(dictionary! { "Type" => "OCG", "Name" => Object::string_literal("kapali") });
        d.catalog_mut().unwrap().set("OCProperties", dictionary! {
            "OCGs" => vec![acik.into(), kapali.into()],
            "D" => dictionary! { "BaseState" => "OFF", "ON" => vec![acik.into()] },
        });
        d.save(&x).unwrap();
        let h = a.0.join("h.pdf");
        birlestir(&[pdf(&a, "y.pdf", &["iki"]), x], &h).unwrap();
        let d = Document::load(&h).unwrap();
        let k = d.catalog().unwrap().get(b"OCProperties").unwrap().as_dict().unwrap();
        let off = k.get(b"D").unwrap().as_dict().unwrap().get(b"OFF").unwrap().as_array().unwrap();
        assert_eq!(off.len(), 1);
        assert_eq!(d.get_object(off[0].as_reference().unwrap()).unwrap().as_dict().unwrap().get(b"Name").unwrap().as_str().unwrap(), b"kapali");
    }
}
