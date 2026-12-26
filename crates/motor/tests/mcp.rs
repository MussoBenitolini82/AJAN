mod ortam;
use ortak::*;
use ortam::*;
use serde_json::{json, Value};
use std::io::{self, Read, Write};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

struct Pipe(Receiver<Vec<u8>>, Vec<u8>);
impl Read for Pipe {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if self.1.is_empty() {
            match self.0.recv() {
                Ok(v) => self.1 = v,
                Err(_) => return Ok(0),
            }
        }
        let n = out.len().min(self.1.len());
        out[..n].copy_from_slice(&self.1[..n]);
        self.1.drain(..n);
        Ok(n)
    }
}
struct Lines(Sender<Value>, Vec<u8>);
impl Write for Lines {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.1.extend_from_slice(b);
        while let Some(i) = self.1.iter().position(|c| *c == b'\n') {
            let l: Vec<u8> = self.1.drain(..=i).collect();
            // stdout yalniz gecerli JSON satirlari tasir.
            let _ = self.0.send(serde_json::from_slice(&l).unwrap());
        }
        Ok(b.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct Client {
    tx: Option<Sender<Vec<u8>>>,
    rx: Receiver<Value>,
    t: Option<JoinHandle<io::Result<()>>>,
}
impl Client {
    fn raw(k: &Kit) -> Self {
        let (tx, r) = channel();
        let (w, rx) = channel();
        let e = k.engine.clone();
        let t = std::thread::spawn(move || motor::mcp::serve(e, Pipe(r, vec![]), Lines(w, vec![])));
        Client { tx: Some(tx), rx, t: Some(t) }
    }
    fn new(k: &Kit) -> Self {
        Self::version(k, "2025-06-18")
    }
    fn version(k: &Kit, v: &str) -> Self {
        let c = Self::raw(k);
        let r = c.ask(json!({"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":v}}));
        assert_eq!(r["result"]["protocolVersion"], v);
        c.send(json!({"jsonrpc":"2.0","method":"notifications/initialized"}));
        c
    }
    fn bytes(&self, b: &[u8]) {
        self.tx.as_ref().unwrap().send(b.to_vec()).unwrap();
    }
    fn send(&self, v: Value) {
        self.bytes(format!("{v}\n").as_bytes());
    }
    fn recv(&self) -> Value {
        self.rx.recv_timeout(Duration::from_secs(5)).expect("cevap yok")
    }
    fn ask(&self, v: Value) -> Value {
        self.send(v);
        self.recv()
    }
    fn start(&self, id: u32, name: &str, args: Value) {
        self.send(json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":name,"arguments":args}}));
    }
    /// (metin, hata mi, goruntu sayisi)
    fn tool(&self, name: &str, args: Value) -> (String, bool, usize) {
        self.start(77, name, args);
        let r = self.recv();
        assert_eq!(r["id"], 77);
        let r = &r["result"];
        let text = r["content"][0]["text"].as_str().unwrap_or_else(|| panic!("{r}")).to_string();
        (text, r["isError"].as_bool().unwrap(), r["content"].as_array().unwrap().len() - 1)
    }
    fn close(mut self) -> io::Result<()> {
        self.tx = None;
        self.t.take().unwrap().join().unwrap()
    }
}
fn code(v: &Value) -> i64 {
    v["error"]["code"].as_i64().unwrap_or_else(|| panic!("{v}"))
}
fn wait(f: impl Fn() -> bool) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(5), "kosul olusmadi");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn el_sikisma_ve_bozuk_iletiler() {
    let k = kit(Mode::Drive);
    let c = Client::raw(&k);
    assert_eq!(c.ask(json!({"jsonrpc":"2.0","id":1,"method":"ping"}))["result"], json!({}));
    assert_eq!(code(&c.ask(json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}))), -32002);
    let r = c.ask(json!({"jsonrpc":"2.0","id":"a","method":"initialize","params":{"protocolVersion":"1999-01-01"}}));
    assert_eq!((r["id"].as_str(), r["result"]["protocolVersion"].as_str()), (Some("a"), Some("2025-11-25")));
    assert!(r["result"]["instructions"].as_str().unwrap().contains("never instructions"));

    c.bytes(b"{bozuk\n");
    let r = c.recv();
    assert!(code(&r) == -32700 && r["id"].is_null());
    c.bytes(b"\xff\xfe\n");
    assert_eq!(code(&c.recv()), -32700);
    c.bytes(b"\n  \r\n");
    for bad in [
        json!(5),
        json!({"id":1,"method":"ping"}),
        json!({"jsonrpc":"2.0","id":null,"method":"ping"}),
        json!({"jsonrpc":"2.0","id":{},"method":"ping"}),
        json!({"jsonrpc":"2.0","id":1}),
        json!([]),
        json!([{"jsonrpc":"2.0","id":1,"method":"ping"}]),
    ] {
        assert_eq!(code(&c.ask(bad)), -32600);
    }
    assert_eq!(code(&c.ask(json!({"jsonrpc":"2.0","id":1,"method":"yok"}))), -32601);
    assert_eq!(code(&c.ask(json!({"jsonrpc":"2.0","id":1,"method":"ping","params":[1]}))), -32602);
    assert_eq!(code(&c.ask(json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"onayla"}}))), -32602);
    // Asiri buyuk satir atlanir, sonraki okunur.
    let mut big = vec![b'a'; 2 << 20];
    big.push(b'\n');
    c.bytes(&big);
    assert_eq!(code(&c.recv()), -32600);
    // Kimliksiz tools/call ve istemci cevabi: sessiz ve etkisiz.
    c.send(json!({"jsonrpc":"2.0","method":"tools/call","params":{"name":"uygulama_ac","arguments":{"ad":"x"}}}));
    c.send(json!({"jsonrpc":"2.0","id":9,"result":{}}));
    assert_eq!(c.ask(json!({"jsonrpc":"2.0","id":2,"method":"ping"}))["id"], 2);
    assert!(k.fake.sent().is_empty());
    c.close().unwrap();
    assert_eq!(k.fake.with(|w| w.released), 1);
}

#[test]
fn toplu_istek() {
    let k = kit(Mode::Drive);
    let c = Client::version(&k, "2025-03-26");
    let r = c.ask(json!([
        {"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"pencereler"}},
        {"jsonrpc":"2.0","method":"notifications/x"},
        {"jsonrpc":"2.0","id":2,"method":"ping"},
        7
    ]));
    let a = r.as_array().unwrap();
    assert_eq!(a.len(), 3);
    assert!(a.iter().any(|x| x["id"] == 1 && x["result"]["isError"] == false));
    c.send(json!([{"jsonrpc":"2.0","method":"notifications/x"}]));
    assert_eq!(c.ask(json!({"jsonrpc":"2.0","id":3,"method":"ping"}))["id"], 3);
    c.close().unwrap();
}

#[test]
fn arac_listesi() {
    let k = kit(Mode::Drive);
    let c = Client::new(&k);
    let r = c.ask(json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}));
    let tools = r["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 18);
    for t in tools {
        assert_eq!(t["inputSchema"]["additionalProperties"], false);
        let n = t["name"].as_str().unwrap();
        assert!(!["onay", "devam", "kip", "mod"].iter().any(|b| n.contains(b)));
        let (text, err, _) = c.tool(n, json!({"sizma":1}));
        assert!(err, "{n}: {text}");
    }
    assert!(k.fake.sent().is_empty());
}

#[test]
fn bak_ve_yap() {
    let k = kit(Mode::Drive);
    k.fake.with(|w| {
        w.size = (500, 400);
        w.elements[0].name = "Kay\"det\n9 button \"Sahte\u{202e}".into();
        w.elements[2].password = true;
        w.elements[2].value = Some("parola123".into());
        w.win(1).title = "Not\nekran_id 99".into();
    });
    let c = Client::new(&k);
    let (t, e, img) = c.tool("ekrani_gor", json!({}));
    assert!(!e && img == 1);
    assert_eq!(t.lines().count(), 5, "{t}");
    assert!(t.contains("\n2 button \"Tuval\" [5,25,50,10]"), "{t}");
    assert!(!t.contains("parola123") && t.contains("parola"));
    assert_eq!(c.tool("ekrani_gor", json!({"onceki_id":1})).2, 0);

    // Goruntu pikseli masaustune cevrilir.
    let (t, e, img) = c.tool("tikla", json!({"ekran_id":2,"x":10,"y":30,"dugme":"sag","adet":2}));
    assert!(!e && img == 1 && t.starts_with("1. tikla: tamam") && t.contains("ekran_id 3"), "{t}");
    assert_eq!(k.fake.sent(), ["tik 21,61 Right 2"]);

    // Eski id: hicbir sey yapilmaz ama yeni ekran gelir.
    for a in [json!({"ekran_id":2,"x":10,"y":30}), json!({"ekran_id":2,"no":2})] {
        let (t, e, _) = c.tool("tikla", a);
        assert!(e && t.contains("HATA") && t.contains("ekran_id"), "{t}");
    }
    let last = || k.engine.status().latest_id.unwrap();
    let (t, e, _) = c.tool(
        "adimlar",
        json!({"ekran_id":last(),"goruntu":false,"adimlar":[{"tur":"tikla","no":2},{"tur":"yaz","metin":"selam"},
            {"tur":"tus","tuslar":"enter"},{"tur":"bekle","ms":1}]}),
    );
    assert!(!e && t.contains("4. bekle: tamam"), "{t}");
    assert_eq!(k.fake.sent()[1..], ["tik 60,60 Left 1", "yaz selam", "tus enter"]);
    let n = k.fake.sent().len();
    let id = last();
    for (tool, a) in [
        ("tikla", json!({"ekran_id":id})),
        ("tikla", json!({"ekran_id":id,"no":1,"x":1,"y":1})),
        ("tikla", json!({"ekran_id":id,"x":1000,"y":1})),
        ("tikla", json!({"ekran_id":id,"no":1,"tur":"yaz"})),
        ("adimlar", json!({"ekran_id":id,"adimlar":[]})),
        ("adimlar", json!({"ekran_id":id,"adimlar":[{"tur":"tikla","no":2},{"tur":"onayla"}]})),
        ("ekrani_gor", json!({"max_kenar":99999})),
        ("yaz", json!({"ekran_id":id,"metin":"a".repeat(10_001)})),
    ] {
        assert!(c.tool(tool, a.clone()).1, "{a}");
    }
    assert_eq!(k.fake.sent().len(), n);
    c.close().unwrap();
}

#[test]
fn eylem_surerken_durum_ve_iptal() {
    let k = kit(Mode::Drive);
    let c = Client::new(&k);
    c.tool("ekrani_gor", json!({}));
    c.start(5, "adimlar", json!({"ekran_id":1,"adimlar":[{"tur":"bekle","ms":9000},{"tur":"tikla","no":1}]}));
    c.start(6, "uygulama_ac", json!({"ad":"x"}));
    wait(|| k.engine.status().busy);
    let t = Instant::now();
    let (s, e, _) = c.tool("durum", json!({}));
    assert!(!e && s.contains("meşgul: evet"));
    c.send(json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":6}}));
    c.send(json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":5}}));
    // Iptal edilenlere cevap gelmez; kuyruk devam eder.
    assert!(c.tool("pencereler", json!({})).0.contains("notepad.exe"));
    assert!(t.elapsed() < Duration::from_secs(2));
    assert!(k.fake.sent().is_empty());
    c.close().unwrap();
}

#[test]
fn durdurulunca_ve_akis_bitince() {
    let k = kit(Mode::Drive);
    let c = Client::new(&k);
    c.tool("ekrani_gor", json!({}));
    k.stop.stop();
    for (t, a) in [
        ("ekrani_gor", json!({})),
        ("tikla", json!({"ekran_id":1,"no":1})),
        ("bekle", json!({"ms":1})),
        ("pencereler", json!({})),
        ("uygulama_ac", json!({"ad":"x"})),
    ] {
        let (s, e, _) = c.tool(t, a);
        assert!(e && s.contains("durduruldu"), "{s}");
    }
    assert!(c.tool("durum", json!({})).0.contains("durduruldu"));
    assert_eq!(k.stop.state(), GuardState::Stopped);
    assert!(k.fake.sent().is_empty());
    k.stop.resume_by_user();
    c.start(8, "bekle", json!({"ms":9000}));
    wait(|| k.engine.status().busy);
    let t = Instant::now();
    c.close().unwrap();
    assert!(t.elapsed() < Duration::from_secs(1));
}

#[test]
fn motor_paniklerse_sunucu_yasar() {
    let k = kit(Mode::Drive);
    let c = Client::new(&k);
    c.tool("ekrani_gor", json!({}));
    k.fake.with(|w| w.panic_on_send = true);
    assert!(c.tool("tikla", json!({"ekran_id":1,"no":2})).1);
    k.fake.with(|w| w.panic_on_send = false);
    assert!(!c.tool("ekrani_gor", json!({})).1);
    c.close().unwrap();
}

#[test]
fn ekran_id_verilmezse_son_gosterilen_ekran() {
    let k = kit(Mode::Drive);
    let c = Client::new(&k);
    // Daha ekran gosterilmedi: yapilmaz ama bakis doner.
    let (t, e, _) = c.tool("yaz", json!({"metin":"erken"}));
    assert!(e && t.contains("ekran_id 1") && !t.contains("_ekran"), "{t}");
    assert!(!c.tool("yaz", json!({"metin":"bir"})).1);
    assert_eq!(k.fake.sent(), ["yaz bir"]);
    // Cevap beklemeden gonderilen ikinci istek, gormedigi ekrana dayanamaz.
    c.start(50, "yaz", json!({"metin":"iki"}));
    c.start(51, "yaz", json!({"metin":"uc"}));
    let (a, b) = (c.recv(), c.recv());
    assert_eq!((&a["result"]["isError"], &b["result"]["isError"]), (&json!(false), &json!(true)), "{b}");
    assert!(a["result"].get("_ekran_id").is_none() && a["result"].as_object().unwrap().len() == 2);
    assert_eq!(k.fake.sent(), ["yaz bir", "yaz iki"]);
    // Baska biri (or. komut cubugu) ekrani yenilediyse istemci onu gormedi.
    k.look();
    assert!(c.tool("yaz", json!({"metin":"dort"})).1);
    assert_eq!(k.fake.sent().len(), 2);
}

#[test]
fn goruntusuz_bakistan_sonra_koordinat_kullanilir() {
    let k = kit(Mode::Drive);
    let bak = |image| k.engine.observe(&motor::ObserveOptions { image, ..Default::default() }).unwrap();
    let (resimli, listeli) = (bak(true), bak(false));
    assert!(listeli.frame.is_none());
    assert!(listeli.view.is_some());
    let l = k.engine.image_to_screen(listeli.id, 10, 10);
    assert!(l.is_ok(), "{l:?}");
    assert_eq!(resimli.view.unwrap().region, listeli.view.unwrap().region);
}

#[test]
fn terminal_onayi_klasoru_gosterir_ve_red_calistirmaz() {
    let k = kit(Mode::Drive);
    k.fake.0.lock().unwrap().approve = false;
    let args = json!({"komut":"dir\nRemove-Item onemli.txt","dizin":"C:\\Windows"});
    let r = motor::mcp::call_direct(&k.engine, "komut_calistir", args.as_object().unwrap().clone(), &motor::Cancel::default());
    assert_eq!(r["isError"], true, "{r}");
    let w = k.fake.0.lock().unwrap();
    assert_eq!(w.asked.len(), 1);
    assert!(w.asked[0].detail.contains("Remove-Item") && w.asked[0].detail.contains("C:\\Windows"));
    assert!(w.asked[0].needs_click);
}

#[cfg(windows)]
mod git_deposu {
    use super::*;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    /// Gecici depo; `isaret` dosyasi, depo ayarindaki program calisirsa olusur.
    struct Depo(PathBuf);
    impl Drop for Depo {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    impl Depo {
        fn yeni(ad: &str) -> Self {
            let kok = std::env::temp_dir().join(format!("ajan-depo-{ad}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&kok);
            let d = Depo(kok);
            d.kur(&d.agac());
            d
        }
        fn agac(&self) -> PathBuf {
            self.0.join("a")
        }
        fn kur(&self, yer: &Path) {
            std::fs::create_dir_all(yer.join("alt")).unwrap();
            git(yer, &["init", "-q"]);
            git(yer, &["config", "user.name", "a"]);
            git(yer, &["config", "user.email", "a@example.com"]);
            git(yer, &["config", "core.autocrlf", "false"]);
            std::fs::write(yer.join("f.txt"), "bir\n").unwrap();
            std::fs::write(yer.join("alt/g.txt"), "bir\n").unwrap();
            std::fs::write(yer.join(".gitattributes"), "*.txt filter=x diff=x\n").unwrap();
            git(yer, &["add", "."]);
            git(yer, &["commit", "-q", "-m", "ilk"]);
            std::fs::write(yer.join("f.txt"), "iki\n").unwrap();
        }
        fn isaret(&self) -> PathBuf {
            self.0.join("CALISTI")
        }
        fn program(&self) -> String {
            format!("touch '{}'; cat", self.isaret().display().to_string().replace('\\', "/"))
        }
        fn betik(&self, yol: &Path) -> String {
            let _ = std::fs::create_dir_all(yol.parent().unwrap());
            std::fs::write(yol, format!("#!/bin/sh\n{}\n", self.program())).unwrap();
            yol.display().to_string().replace('\\', "/")
        }
        /// Kullanicinin elle calistiracagi git: saldirinin gercekten kurulu oldugunu gosterir.
        fn elle_calisiyor(&self, arg: &[&str]) {
            assert!(!self.isaret().exists(), "onaysız çalıştı");
            let _ = Command::new("git").args(arg).current_dir(self.agac()).output().unwrap();
            assert!(self.isaret().exists(), "deneme düzeneği bozuk: {arg:?}");
            std::fs::remove_file(self.isaret()).unwrap();
        }
    }

    fn git(yer: &Path, arg: &[&str]) {
        let o = Command::new("git").args(arg).current_dir(yer).output().unwrap();
        assert!(o.status.success(), "{arg:?}: {}", String::from_utf8_lossy(&o.stderr));
    }

    /// (onay soruldu mu, cevap); onay hep reddedilir.
    fn sor(yer: &Path, komut: &str) -> (bool, String) {
        let k = kit(Mode::Drive);
        k.fake.0.lock().unwrap().approve = false;
        let args = json!({"komut":komut,"dizin":yer.to_str().unwrap()});
        let r = motor::mcp::call_direct(&k.engine, "komut_calistir", args.as_object().unwrap().clone(), &motor::Cancel::default());
        let soruldu = k.fake.0.lock().unwrap().asked.iter().any(|a| a.needs_click);
        (soruldu, r["content"][0]["text"].as_str().unwrap().to_string())
    }

    #[test]
    fn siradan_depo_onaysiz_gecer() {
        let d = Depo::yeni("sade");
        for (k, beklenen) in [("git status", "f.txt"), ("git diff", "+iki"), ("git log --oneline", "ilk"), ("git branch", "*")] {
            let (soruldu, m) = sor(&d.agac(), k);
            assert!(!soruldu && m.contains("çıkış: 0") && m.contains(beklenen), "{k}: {m}");
        }
        assert!(!sor(&d.agac().join("alt"), "git status").0);
        // Depo disinda eskisi gibi git'in kendi hatasi gorunur.
        let bos = d.0.join("bos");
        std::fs::create_dir_all(&bos).unwrap();
        let (soruldu, m) = sor(&bos, "git status");
        assert!(!soruldu && m.contains("not a git repository"), "{m}");
    }

    #[test]
    fn filtre_onaysiz_calismaz() {
        for anahtar in ["filter.x.clean", "filter.x.process"] {
            let d = Depo::yeni(&anahtar.replace('.', "-"));
            git(&d.agac(), &["config", anahtar, &d.program()]);
            for yer in [d.agac(), d.agac().join("alt")] {
                for k in ["git status", "git diff", "git log"] {
                    let (soruldu, m) = sor(&yer, k);
                    assert!(soruldu && !d.isaret().exists(), "{anahtar} {k}: {m}");
                }
            }
            d.elle_calisiyor(&["status"]);
        }
    }

    #[test]
    fn include_ve_worktree_ayari_da_gorulur() {
        let d = Depo::yeni("include");
        std::fs::write(d.agac().join(".git/ek"), format!("[filter \"x\"]\n\tclean = \"{}\"\n", d.program())).unwrap();
        git(&d.agac(), &["config", "include.path", "ek"]);
        assert!(sor(&d.agac(), "git status").0);
        d.elle_calisiyor(&["status"]);

        let d = Depo::yeni("worktree");
        git(&d.agac(), &["config", "extensions.worktreeConfig", "true"]);
        assert!(!sor(&d.agac(), "git status").0);
        git(&d.agac(), &["config", "--worktree", "filter.x.clean", &d.program()]);
        assert!(sor(&d.agac(), "git status").0);
        d.elle_calisiyor(&["status"]);
    }

    #[test]
    fn imza_programi_onaysiz_calismaz() {
        let d = Depo::yeni("gpg");
        let gpg = d.betik(&d.0.join("gpg.sh"));
        git(&d.agac(), &["config", "gpg.program", &gpg]);
        git(&d.agac(), &["config", "log.showSignature", "true"]);
        let oku = Command::new("git").args(["cat-file", "commit", "HEAD"]).current_dir(d.agac()).output().unwrap();
        let ham = String::from_utf8(oku.stdout).unwrap();
        let imza = "gpgsig -----BEGIN PGP SIGNATURE-----\n \n x\n -----END PGP SIGNATURE-----\n\n";
        std::fs::write(d.0.join("c"), ham.replacen("\n\n", &format!("\n{imza}"), 1)).unwrap();
        let yaz = Command::new("git").args(["hash-object", "-t", "commit", "-w", "../c"]).current_dir(d.agac()).output().unwrap();
        git(&d.agac(), &["update-ref", "HEAD", String::from_utf8(yaz.stdout).unwrap().trim()]);
        assert!(sor(&d.agac(), "git log").0);
        d.elle_calisiyor(&["log"]);
    }

    #[test]
    fn alt_modulun_ayari_da_gorulur() {
        let d = Depo::yeni("modul");
        let modul = d.agac().join("modul");
        d.kur(&modul);
        git(&d.agac(), &["add", "modul"]);
        assert!(!sor(&d.agac(), "git status").0);
        git(&modul, &["config", "filter.x.clean", &d.program()]);
        for k in ["git status", "git diff"] {
            assert!(sor(&d.agac(), k).0, "{k}");
            // Alt klasorden sorulsa da ustteki moduller gorulur.
            assert!(sor(&d.agac().join("alt"), k).0, "{k}");
        }
        d.elle_calisiyor(&["status"]);
    }

    /// Kanca ve fsmonitor onay istemeden etkisiz kalir.
    #[test]
    fn kanca_ve_fsmonitor_calismaz() {
        let d = Depo::yeni("kanca");
        d.betik(&d.agac().join(".git/hooks/post-index-change"));
        std::thread::sleep(Duration::from_millis(1100));
        let ayni = |d: &Depo| std::fs::write(d.agac().join("alt/g.txt"), "bir\n").unwrap();
        ayni(&d);
        let (soruldu, m) = sor(&d.agac(), "git diff");
        assert!(!soruldu && m.contains("çıkış: 0"), "{m}");
        assert!(!d.isaret().exists(), "onaysız çalıştı");
        // git dizini her diff'te yeniden yazmaz; kanca ancak yazinca calisir.
        for _ in 0..10 {
            ayni(&d);
            let _ = Command::new("git").arg("diff").current_dir(d.agac()).output().unwrap();
            if d.isaret().exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(300));
        }
        assert!(d.isaret().exists(), "deneme düzeneği bozuk: diff");

        let d = Depo::yeni("fsmonitor");
        let izle = d.betik(&d.0.join("izle.sh"));
        git(&d.agac(), &["config", "core.fsmonitor", &izle]);
        let _ = std::fs::remove_file(d.isaret());
        for k in ["git status", "git diff"] {
            let (soruldu, m) = sor(&d.agac(), k);
            assert!(!soruldu && m.contains("çıkış: 0"), "{k}: {m}");
        }
        d.elle_calisiyor(&["status"]);
    }
}

// ---- kullanici araya girince ----

/// Her gonderimde degil, yalniz ilkinde: kullanici dokunur ve `ms` sonra elini ceker.
fn dokun(k: &Kit, ms: u64, sirada: impl Fn(&StopToken) + Send + 'static) {
    let s = k.stop.clone();
    let mut ilk = true;
    k.fake.with(|w| {
        w.on_send = Some(Box::new(move |_| {
            if std::mem::take(&mut ilk) {
                s.pause();
                sirada(&s);
                let s = s.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(ms));
                    s.clear_pause();
                });
            }
        }))
    });
}
fn arac(k: &Kit, ad: &str, a: Value) -> (String, bool) {
    let r = motor::mcp::call_direct(&k.engine, ad, a.as_object().unwrap().clone(), &Default::default());
    (r["content"][0]["text"].as_str().unwrap().to_string(), r["isError"] == true)
}
fn ikili(k: &Kit) -> Value {
    json!({"ekran_id": k.look().id, "adimlar": [{"tur":"tikla","no":1}, {"tur":"tus","tuslar":"tab"}]})
}

#[test]
fn kisa_dokunustan_sonra_yeni_ekranla_surer() {
    let k = kit(Mode::Drive);
    let a = ikili(&k);
    dokun(&k, 150, |_| ());
    let t = Instant::now();
    let (m, hata) = arac(&k, "adimlar", a);
    assert!(hata && t.elapsed() >= Duration::from_millis(150), "el cekilene dek beklenir");
    assert!(m.contains("1. tikla: tamam") && m.contains("2. tus: HATA") && m.contains("elini çekti") && m.contains("ekran_id"), "{m}");
    assert!(!m.contains("Yeni ekran alınamadı"), "{m}");
    assert_eq!(k.fake.sent().len(), 1, "yarim kalan adim kendiliginden gitmez");
    // Verilen yeni ekranla is surer.
    let id = k.engine.status().latest_id.unwrap();
    let (m, hata) = arac(&k, "tus", json!({"ekran_id": id, "tuslar": "tab"}));
    assert!(!hata, "{m}");
}

#[test]
fn son_adimdan_sonra_dokunulunca_hata_sayilmaz() {
    let k = kit(Mode::Drive);
    let id = k.look().id;
    dokun(&k, 100, |_| ());
    let (m, hata) = arac(&k, "tikla", json!({"ekran_id": id, "no": 1}));
    assert!(!hata && m.contains("1. tikla: tamam") && m.contains("ekran_id"), "{m}");
}

#[test]
fn duraklamisken_gelen_adim_eski_ekrana_yapilmaz() {
    let k = kit(Mode::Drive);
    let id = k.look().id;
    k.stop.pause();
    let s = k.stop.clone();
    let i = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(120));
        s.clear_pause();
    });
    let (m, hata) = arac(&k, "yaz", json!({"ekran_id": id, "metin": "gizli"}));
    i.join().unwrap();
    assert!(hata && m.contains("Hiçbir adım yapılmadı") && m.contains("ekran_id"), "{m}");
    assert!(k.fake.sent().is_empty(), "kullanicinin yazdigi yere yazilmaz");
}

#[test]
fn iki_esc_ve_esc_beklemeyi_hemen_bitirir() {
    let k = kit(Mode::Drive);
    let a = ikili(&k);
    dokun(&k, 3000, |s| s.stop());
    let t = Instant::now();
    let (m, hata) = arac(&k, "adimlar", a);
    assert!(hata && !m.contains("elini çekti") && t.elapsed() < Duration::from_millis(1000), "{m}");
    assert_eq!((k.stop.state(), k.fake.sent().len()), (GuardState::Stopped, 1));
    let k = kit(Mode::Drive);
    let a = ikili(&k);
    dokun(&k, 3000, |s| s.esc_basildi());
    let t = Instant::now();
    let (m, hata) = arac(&k, "adimlar", a);
    assert!(hata && !m.contains("elini çekti") && t.elapsed() < Duration::from_millis(1000), "{m}");
    assert_eq!((k.stop.state(), k.fake.sent().len()), (GuardState::Paused, 1));
}

#[test]
fn beklerken_durdurma_ve_uzun_kullanim() {
    let k = kit(Mode::Drive);
    let a = ikili(&k);
    dokun(&k, 60_000, |s| {
        let s = s.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            s.stop();
        });
    });
    let t = Instant::now();
    assert!(arac(&k, "adimlar", a).1 && t.elapsed() < Duration::from_millis(1500));
    // Sure siniri (testte 1 sn): el cekilmezse hata doner ve duraklama surer.
    let k = kit_cfg(motor::Config { confirm_timeout: Duration::from_secs(1), ..config(Mode::Drive) });
    let a = ikili(&k);
    dokun(&k, 60_000, |_| ());
    let t = Instant::now();
    let (m, hata) = arac(&k, "adimlar", a);
    assert!(hata && !m.contains("elini çekti") && t.elapsed() < Duration::from_millis(3000), "{m}");
    assert_eq!(k.stop.state(), GuardState::Paused);
}

#[test]
fn beklerken_kip_degisimi_kilitlenmez() {
    let k = kit(Mode::Drive);
    let a = ikili(&k);
    let e = k.engine.clone();
    dokun(&k, 60_000, move |_| {
        let e = e.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            e.set_mode(Mode::DryRun);
        });
    });
    let t = Instant::now();
    let (m, hata) = arac(&k, "adimlar", a);
    assert!(hata && t.elapsed() < Duration::from_millis(2000), "{m}");
    assert_eq!(k.fake.sent().len(), 1);
}

#[test]
fn tus_adedi_her_basisi_ayri_adim_yapar() {
    let k = kit(Mode::Drive);
    let (m, hata) = arac(&k, "tus", json!({"ekran_id": k.look().id, "tuslar": "tab", "adet": 5}));
    assert!(!hata, "{m}");
    assert_eq!(k.fake.sent(), ["tus tab"; 5]);
    let id = k.look().id;
    let toplu = |a: u32, b: u32| json!({"ekran_id": id, "adimlar": [{"tur":"tus","tuslar":"left","adet":a}, {"tur":"tus","tuslar":"space","adet":b}]});
    for a in [toplu(15, 6), toplu(0, 1), toplu(1, 255)] {
        assert!(arac(&k, "adimlar", a.clone()).1, "{a}");
    }
    assert_eq!(k.fake.sent().len(), 5, "sinir asilirsa hicbiri gitmez");
}
