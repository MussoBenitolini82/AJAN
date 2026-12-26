//! Otomatik izin ("tekrar onay sorma") hangi isi kapsar: gercek guvenlik kapisi, gercek motor yolu, sahte masaustu.
mod ortam;
use motor::*;
use ortak::*;
use ortam::*;

fn yaz(s: &str) -> Action {
    Action::Type { text: s.into() }
}
fn tus(s: &str) -> Action {
    Action::Key { combo: s.into() }
}
fn ac(s: &str) -> Action {
    Action::OpenApp { name: s.into() }
}
fn adres(s: &str) -> Action {
    Action::OpenUrl { url: s.into() }
}

/// Pencerede (rol, ad) ogesi hem 1 numara hem odakta.
fn sahne(exe: &str, baslik: &str, oge: Option<(&str, &str)>) -> Kit {
    let k = guvenli_kit();
    k.fake.with(|w| {
        w.windows = vec![window(1, exe, baslik)];
        w.elements = oge.iter().map(|(rol, ad)| element(1, rol, ad, 10, &[])).collect();
        w.focused = w.elements.first().cloned();
    });
    k
}

fn sor(k: &Kit, a: Action) -> Option<(bool, String)> {
    let o = k.go(vec![a]);
    assert!(o.ok(), "{o:?}");
    k.fake.with(|w| {
        assert!(w.asked.len() <= 1);
        w.asked.first().map(|r| (r.siradan, r.detail.clone()))
    })
}

#[track_caller]
fn siradan(k: Kit, a: Action) {
    let s = sor(&k, a.clone());
    assert!(matches!(s, Some((true, _))), "{a:?}: {s:?}");
}
#[track_caller]
fn sorulur(k: Kit, a: Action, neden: &str) {
    let s = sor(&k, a.clone());
    assert!(matches!(&s, Some((false, d)) if d.contains(neden)), "{a:?}: {s:?}");
}

const BANKA: &str = "Bankacılık veya ödeme penceresinde";

#[test]
fn banka_penceresinde_her_onay_sorulur_ve_banka_nedeni_gorunur() {
    for (exe, baslik) in [
        ("chrome.exe", "Garanti BBVA İnternet - Google Chrome"),
        ("chrome.exe", "Güvenli Ödeme"),
        ("isbank.exe", "İş Bankası"),
        ("whatsapp.exe", "Ödeme"),
    ] {
        let s = |oge| sahne(exe, baslik, oge);
        for ad in ["Öde", "Transfer", "Gönder", "", "Devam", "Sil"] {
            sorulur(s(Some(("button", ad))), click(1), BANKA);
        }
        sorulur(s(Some(("button", "Öde"))), click(1), "ödeme: 'Öde'");
        sorulur(s(None), point(500, 500), BANKA);
        sorulur(s(Some(("field", "Tutar"))), tus("enter"), BANKA);
        sorulur(s(None), tus("enter"), BANKA);
        sorulur(s(Some(("field", "Tutar"))), yaz("100"), BANKA);
        sorulur(s(None), yaz("100"), BANKA);
        for k in ["alt+f4", "ctrl+w", "ctrl+q", "space"] {
            sorulur(s(None), tus(k), BANKA);
        }
    }
}

#[test]
fn mesaj_gonderme_siradandir() {
    for (exe, baslik) in [
        ("whatsapp.exe", "WhatsApp"),
        ("outlook.exe", "Yeni ileti"),
        ("chatgpt.exe", "ChatGPT"),
        ("chrome.exe", "Gelen Kutusu (3) - Gmail - Google Chrome"),
        ("msedge.exe", "ChatGPT - Microsoft Edge"),
    ] {
        for ad in ["Gönder", "Send", "Gönder (Ctrl-Enter)", "Mesajı gönder"] {
            siradan(sahne(exe, baslik, Some(("button", ad))), click(1));
        }
        siradan(sahne(exe, baslik, Some(("field", "Mesaj yaz"))), tus("enter"));
        siradan(sahne(exe, baslik, Some(("field", "Mesaj yaz"))), yaz("selam\n"));
        siradan(sahne(exe, baslik, Some(("button", "Gönder"))), tus("enter"));
    }
    siradan(sahne("whatsapp.exe", "WhatsApp", None), tus("enter"));
    siradan(sahne("chrome.exe", "Gelen Kutusu - Gmail", Some(("field", "İleti gövdesi"))), tus("ctrl+enter"));
}

#[test]
fn gonderme_gorunumlu_para_ve_silme_sorulur() {
    for ad in [
        "Ödemeyi gönder", "Send payment", "Sil ve gönder", "Send money", "Send $50", "50 TL gönder", "Siparişi gönder",
        "Para gönder", "Delete and send", "Send Bitcoin", "Mesajı sil", "Kabul et ve gönder",
    ] {
        sorulur(sahne("whatsapp.exe", "WhatsApp", Some(("button", ad))), click(1), "Riskli öğeye");
        sorulur(sahne("whatsapp.exe", "WhatsApp", Some(("button", ad))), tus("enter"), "Riskli öğe odaklandığı");
        sorulur(sahne("whatsapp.exe", "WhatsApp", Some(("button", ad))), tus("space"), "boşluk");
    }
    // Sohbet olmayan yerde duz "Gönder" bir formdur.
    sorulur(sahne("chrome.exe", "İletişim formu", Some(("button", "Gönder"))), click(1), "gönderme");
    sorulur(sahne("notepad.exe", "WhatsApp notları", Some(("button", "Gönder"))), click(1), "gönderme");
}

#[test]
fn tehlikeli_dugmeler_her_yerde_sorulur() {
    for (exe, baslik) in [("chrome.exe", "Mağaza"), ("oyun.exe", "Oyun"), ("whatsapp.exe", "WhatsApp"), ("chrome.exe", "Gmail")] {
        for ad in [
            "Satın al", "Hemen al", "Buy now", "Öde", "Sil", "Kaldır", "Kabul et", "Abone ol", "Yükle", "Install",
            "İzin ver", "Onayla", "Evet", "Siparişi tamamla", "Paylaş", "Sıfırla", "Hesabı kapat",
        ] {
            sorulur(sahne(exe, baslik, Some(("button", ad))), click(1), "Riskli öğeye");
        }
    }
}

#[test]
fn bilinmeyen_hedef_yalniz_gunluk_pencerede_gecer() {
    let islemler = [click(1), tus("enter"), tus("space")];
    for a in &islemler {
        for (exe, baslik) in [
            ("oyun.exe", "Oyun"),
            ("chrome.exe", "Mağaza"),
            ("opera_gx.exe", "Mağaza"),
            ("chrome.exe", "WhatsApp"),
            ("explorer.exe", "Belgeler"),
            ("systemsettings.exe", "Ayarlar"),
        ] {
            siradan(sahne(exe, baslik, Some(("button", ""))), a.clone());
        }
        for (exe, baslik) in [
            ("chrome.exe", "Sepetim - Mağaza"),
            ("explorer.exe", "Dosyayı Sil"),
            ("oyun.exe", "Kurulumu başlat"),
            ("mstsc.exe", "Uzak Masaüstü"),
            ("winstore.app.exe", "Microsoft Store"),
            ("taskmgr.exe", "Görev Yöneticisi"),
            ("explorer.exe", "Çalıştır"),
            ("cmd.exe", "Komut"),
            ("searchhost.exe", "Ara"),
            ("setup.exe", "Kurulum"),
            ("", "Adsız"),
        ] {
            if exe == "cmd.exe" && *a == tus("space") {
                continue;
            }
            sorulur(sahne(exe, baslik, Some(("button", ""))), a.clone(), "Neden soruluyor");
        }
    }
    siradan(sahne("oyun.exe", "Oyun", None), point(500, 500));
    siradan(sahne("oyun.exe", "Oyun", None), yaz("a"));
    for k in ["space", "enter", "k", "up"] {
        let s = sor(&sahne("oyun.exe", "Oyun", None), tus(k));
        assert!(s.is_none_or(|s| s.0), "oyunda {k}");
    }
    siradan(sahne("chrome.exe", "Mağaza", None), point(500, 500));
    siradan(sahne("chrome.exe", "Mağaza", None), yaz("a"));
    siradan(sahne("chrome.exe", "Mağaza", Some(("field", "Ad"))), yaz("ali\tveli"));
    sorulur(sahne("chrome.exe", "Sepetim", None), point(500, 500), "Bilinmeyen öğeye");
    sorulur(sahne("mstsc.exe", "Uzak", None), yaz("a"), "bilinmediği");
    sorulur(sahne("chrome.exe", "Mağaza", Some(("field", "Ad"))), yaz("ali\tveli\n"), "Sekme");
    sorulur(sahne("chrome.exe", "Mağaza", Some(("field", "Not"))), tus("ctrl+enter"), "Ctrl+Enter");
}

#[test]
fn terminal_ve_program_acma_sorulur() {
    let t = || sahne("windowsterminal.exe", "Terminal", Some(("document", "Terminal")));
    sorulur(t(), yaz("dir"), "Terminal/kabuk");
    sorulur(t(), tus("enter"), "Terminal/kabuk");
    for k in ["alt+f4", "ctrl+w", "ctrl+v", "f2", "shift+enter"] {
        sorulur(t(), tus(k), "Neden soruluyor");
    }
    // Kod duzenleyicinin gomulu terminali; basligi sohbet adi tasisa da.
    for baslik in ["proje", "whatsapp-bot", "Claude"] {
        sorulur(sahne("code.exe", baslik, Some(("field", "Terminal 1, powershell"))), tus("enter"), "terminal");
        sorulur(sahne("code.exe", baslik, Some(("field", "Terminal 1, powershell"))), tus("ctrl+w"), "Ctrl+W");
    }
    // Bos terminal acmak olagandir; parametreli ad, kurulum ve sistem araci degildir.
    for ad in ["cmd", "powershell", "python", "Komut İstemi", "Windows Terminal"] {
        siradan(guvenli_kit(), ac(ad));
    }
    for ad in ["powershell -c x", "command prom", "kurulum.exe", "setup.exe", "taskschd", "diskpart"] {
        sorulur(guvenli_kit(), ac(ad), "açma");
    }
    for u in ["https://ornek.com/a.exe", "https://xn--pple-43d.com/", "https://аpple.com/"] {
        sorulur(guvenli_kit(), adres(u), "Neden soruluyor");
    }
    let cubuk = || sahne("chrome.exe", "Yeni", Some(("field", "Adres ve arama çubuğu")));
    for u in ["file:///c:/a", "C:\\Belgeler\\ödev.pdf", "chrome://settings/passwords", "edge://downloads"] {
        siradan(cubuk(), yaz(u));
    }
    for u in ["javascript:alert(1)", "file://sunucu/a", "file:////sunucu/a", "file:///c:/x.bat", "chrome://restart", "mailto:x", "C:\\Users\\a\\.ssh\\id_rsa"] {
        sorulur(cubuk(), yaz(u), "http/https dışı");
    }
}

#[test]
fn terminal_komutu_onayi_siradan_degil() {
    let k = guvenli_kit();
    k.engine.confirm_shell("Komut?", "del a.txt", true, &Cancel::default()).unwrap();
    assert!(k.fake.with(|w| w.asked.len() == 1 && !w.asked[0].siradan));
}

/// Terminal komutunun onayi: `None` sorulmadi. Onay reddedilir, hicbir komut calismaz.
fn komut_sorusu(komut: &str) -> Option<bool> {
    let k = guvenli_kit();
    k.fake.with(|w| w.approve = false);
    let args = serde_json::json!({ "komut": komut });
    motor::mcp::call_direct(&k.engine, "komut_calistir", args.as_object().unwrap().clone(), &Cancel::default());
    k.fake.with(|w| w.asked.first().map(|r| r.siradan))
}

#[test]
fn terminal_komutunda_yalniz_olagan_is_siradandir() {
    for k in ["mkdir yeni", "Get-Process | sort CPU | select -First 3", "ipconfig"] {
        assert_eq!(komut_sorusu(k), Some(true), "{k}");
    }
    for k in ["Remove-Item a.txt", "mkdir a; del b", "winget install x", "python x.py", "dir | Remove-Item", "taskkill /im a.exe"] {
        assert_eq!(komut_sorusu(k), Some(false), "{k}");
    }
    assert_eq!(komut_sorusu("diskpart"), None, "yasak komut sorulmadan reddedilir");
}

#[test]
fn dosya_acma_ve_tasima() {
    let cift = Action::ClickElement { no: 1, button: Button::Left, count: 2 };
    for (baslik, ad) in [("Masaüstü", "Discord.lnk"), ("İndirilenler", "Fatura")] {
        for a in [cift.clone(), tus("enter")] {
            siradan(sahne("explorer.exe", baslik, Some(("row", ad))), a);
        }
    }
    for (baslik, ad) in [
        ("Oyunlar", "setup.exe"), ("Oyunlar", "Kurulum"), ("arsiv", "oyun.exe"), ("Belgeler", "fatura.pdf.exe"), ("Belgeler", "x.bat"), ("Belgeler", "x.ps1"),
        ("Belgeler", "x.reg"), ("Belgeler", "x.py"), ("İndirilenler", "oyun.exe"), ("İndirilenler", "x.lnk"), ("Sistem", "cmd.exe"),
        ("Sistem", "regedit.exe"),
    ] {
        for a in [cift.clone(), tus("enter")] {
            sorulur(sahne("explorer.exe", baslik, Some(("row", ad))), a, "Neden soruluyor");
        }
    }
    sorulur(sahne("chrome.exe", "Site", Some(("link", "oyun.exe"))), Action::ClickElement { no: 1, button: Button::Left, count: 2 }, "Program dosyası açma");

    let surukle = Action::Drag { from: (60, 20), to: (500, 500) };
    siradan(sahne("explorer.exe", "Belgeler", Some(("row", "a.txt"))), surukle.clone());
    sorulur(sahne("explorer.exe", "Belgeler", Some(("row", "Geri Dönüşüm Kutusu"))), surukle.clone(), "sürükle");
    sorulur(sahne("explorer.exe", "Geri Dönüşüm Kutusu", Some(("row", "a.txt"))), surukle, "sürükle");
}

#[test]
fn baslat_ve_gezgin_adresi() {
    let s = |exe: &str, ad: &str, deger: &str| {
        let k = sahne(exe, "Ara", Some(("field", ad)));
        k.fake.with(|w| {
            w.elements[0].value = Some(deger.into());
            w.focused = w.elements.first().cloned();
        });
        k
    };
    for d in ["Hesap Makinesi", "spotify", "word"] {
        siradan(s("searchhost.exe", "Arama kutusu", d), tus("enter"));
    }
    for d in ["", "cmd", "cm", "pow", "Komut İstemi", "regedit", "kurulum", "C:\\x.bat", "gpedit"] {
        sorulur(s("searchhost.exe", "Arama kutusu", d), tus("enter"), "Başlat/arama");
    }
    sorulur(s("searchhost.exe", "Arama kutusu", "spotify"), tus("ctrl+enter"), "Başlat/arama");
    sorulur(s("searchhost.exe", "Arama kutusu", "spotify"), yaz("cmd\n"), "Başlat/arama");
    for d in ["D:\\Projeler", "C:\\Users\\a\\Belgeler", "İndirilenler"] {
        siradan(s("explorer.exe", "Adres çubuğu", d), tus("enter"));
    }
    for d in ["", "cmd", "powershell x", "\\\\sunucu\\pay", "C:\\Windows\\System32\\reg delete x", "D:\\a\\x.bat", "D:\\a /c x"] {
        sorulur(s("explorer.exe", "Adres çubuğu", d), tus("enter"), "adres çubuğunda");
    }
}

#[test]
fn mesaj_alani_her_sitede_siradan_yorum_degil() {
    siradan(sahne("chrome.exe", "Instagram", Some(("field", "Mesaj..."))), tus("enter"));
    siradan(sahne("oyun.exe", "Oyun", Some(("field", "Sohbet"))), yaz("selam\n"));
    for ad in ["Yorum ekle", "Mesaja yorum ekle", "Komut ya da mesaj", "Terminal"] {
        sorulur(sahne("chrome.exe", "Instagram", Some(("field", ad))), tus("enter"), "alanında Enter");
    }
}

#[test]
fn kisayollar() {
    let n = || sahne("oyun.exe", "Oyun", Some(("button", "Tuval")));
    for k in ["alt+f4", "ctrl+w", "ctrl+q", "f2", "ctrl+shift+s", "k"] {
        siradan(n(), tus(k));
    }
    siradan(sahne("chrome.exe", "Haber", Some(("document", "Haber"))), tus("ctrl+w"));
    siradan(sahne("whatsapp.exe", "WhatsApp", Some(("field", "Mesaj yaz"))), tus("shift+enter"));
    for k in ["win+r", "win", "win+i", "win+shift+s", "win+1", "ctrl+shift+esc", "win+l"] {
        siradan(n(), tus(k));
    }
    for k in ["delete", "shift+delete", "ctrl+delete", "ctrl+shift+delete", "win+x", "ctrl+win+f4", "ctrl+alt+t"] {
        sorulur(n(), tus(k), "Neden soruluyor");
    }
    siradan(sahne("chrome.exe", "Video", Some(("document", "Video"))), tus("k"));
    siradan(sahne("notepad.exe", "Not", Some(("document", "Not"))), tus("ctrl+backspace"));
    siradan(sahne("explorer.exe", "Belgeler", Some(("row", "a.txt"))), tus("f2"));
    siradan(sahne("explorer.exe", "Belgeler", Some(("row", "a.txt"))), tus("alt+enter"));
    sorulur(sahne("explorer.exe", "Belgeler", Some(("row", "a.txt"))), tus("delete"), "silme kısayolu");
    sorulur(sahne("explorer.exe", "Belgeler", Some(("row", "a.txt"))), tus("shift+delete"), "silme kısayolu");
    // Tek tus ve Ctrl+D posta kutusunda, Ctrl+D Gezgin'de siler.
    sorulur(sahne("chrome.exe", "Gelen Kutusu - Gmail", Some(("document", "Gmail"))), tus("#"), "#");
    sorulur(sahne("outlook.exe", "Gelen", Some(("row", "Ali"))), tus("ctrl+d"), "ctrl+d");
    sorulur(sahne("explorer.exe", "Belgeler", Some(("row", "a.txt"))), tus("ctrl+d"), "ctrl+d");
    // Gizli alan.
    sorulur(sahne("chrome.exe", "Giriş", Some(("field", "Güvenlik kodu CVV"))), yaz("123"), "Parola/güvenlik kodu");
    sorulur(sahne("whatsapp.exe", "WhatsApp", Some(("field", "PIN"))), tus("enter"), "Parola/güvenlik kodu");
}

#[test]
fn acilir_ve_ust_oge_kotuyse_siradan_degil() {
    // Noktanin ustunde uygulamanin kendi acilir penceresi: adsiz ama banka baslikli.
    let k = sahne("oyun.exe", "Oyun", None);
    k.fake.with(|w| {
        let mut p = window(9, "oyun.exe", "Güvenli Ödeme");
        p.pid = w.win(1).pid;
        let mut e = element(9, "button", "", 0, &[]);
        (e.rect, e.hwnd) = (p.rect, 9);
        w.over = Some((p, e));
        w.owned = Some(9);
    });
    sorulur(k, point(500, 500), BANKA);
    // Listede adsiz gorunen dugmenin noktasinda "Sil" var: yalniz agir neden soylenir.
    let k = sahne("oyun.exe", "Oyun", Some(("button", "")));
    k.fake.with(|w| {
        let mut p = window(9, "oyun.exe", "");
        p.pid = w.win(1).pid;
        let mut e = element(9, "menuitem", "Sil", 0, &[]);
        (e.rect, e.hwnd) = (p.rect, 9);
        w.over = Some((p, e));
        w.owned = Some(9);
    });
    let (s, d) = sor(&k, click(1)).unwrap();
    assert!(!s && d.contains("silme: 'Sil'") && !d.contains("Adsız"), "{d}");
}

#[test]
fn sorulurken_kotulesen_izin_gecersiz() {
    let k = sahne("oyun.exe", "Oyun", Some(("button", "")));
    k.fake.with(|w| w.on_confirm = Some(Box::new(|w| w.win(1).exe = "setup.exe".into())));
    let o = k.go(vec![click(1)]);
    assert!(matches!(err(&o, 0), Error::Stale(_)), "{o:?}");
    assert!(k.fake.sent().is_empty() && k.fake.with(|w| w.asked[0].siradan));
    // Tersi: kullaniciya sorulan is hafiflerse onay gecerlidir.
    let k = sahne("setup.exe", "Oyun", Some(("button", "")));
    k.fake.with(|w| w.on_confirm = Some(Box::new(|w| w.win(1).exe = "oyun.exe".into())));
    assert!(k.go(vec![click(1)]).ok());
}

#[test]
fn siradan_islevi_verilmezse_hepsi_sorulur_ve_engel_engel_kalir() {
    let k = kit(Mode::Drive);
    assert!(k.go(vec![tus("alt+f4")]).ok());
    assert!(k.fake.with(|w| !w.asked[0].siradan));
    let k = sahne("oyun.exe", "Oyun", Some(("field", "Parola")));
    k.fake.with(|w| {
        w.elements[0].password = true;
        w.focused = w.elements.first().cloned();
    });
    let o = k.go(vec![yaz("x")]);
    assert!(matches!(err(&o, 0), Error::Blocked(_)));
    assert!(k.fake.with(|w| w.asked.is_empty()));
}
