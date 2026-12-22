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
fn bilinmeyen_hedef_yalniz_siradan_uygulamada_gecer() {
    let islemler = [click(1), tus("enter"), tus("space")];
    for a in &islemler {
        siradan(sahne("oyun.exe", "Oyun", Some(("button", ""))), a.clone());
        for (exe, baslik) in [
            ("chrome.exe", "Mağaza"),
            ("opera_gx.exe", "Mağaza"),
            ("chrome.exe", "WhatsApp"),
            ("explorer.exe", "Belgeler"),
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
    sorulur(sahne("chrome.exe", "Mağaza", None), point(500, 500), "Bilinmeyen öğeye");
    sorulur(sahne("chrome.exe", "Mağaza", None), yaz("a"), "bilinmediği");
    sorulur(sahne("chrome.exe", "Mağaza", Some(("field", "Not"))), tus("ctrl+enter"), "Ctrl+Enter");
}

#[test]
fn terminal_ve_program_acma_sorulur() {
    let t = || sahne("windowsterminal.exe", "Terminal", Some(("document", "Terminal")));
    sorulur(t(), yaz("dir"), "Terminal/kabuk");
    sorulur(t(), tus("enter"), "Terminal/kabuk");
    for k in ["alt+f4", "ctrl+w", "ctrl+v", "f2", "shift+enter"] {
        sorulur(t(), tus(k), "onay gerektirir");
    }
    // Kod duzenleyicinin gomulu terminali; basligi sohbet adi tasisa da.
    for baslik in ["proje", "whatsapp-bot", "Claude"] {
        sorulur(sahne("code.exe", baslik, Some(("field", "Terminal 1, powershell"))), tus("enter"), "terminal");
        sorulur(sahne("code.exe", baslik, Some(("field", "Terminal 1, powershell"))), tus("ctrl+w"), "Ctrl+W");
    }
    for ad in ["cmd", "powershell", "kurulum.exe", "setup.exe", "taskschd", "python"] {
        sorulur(guvenli_kit(), ac(ad), "onay gerektirir");
    }
    for u in ["https://ornek.com/a.exe", "https://xn--pple-43d.com/", "https://аpple.com/"] {
        sorulur(guvenli_kit(), adres(u), "onay gerektirir");
    }
    sorulur(sahne("chrome.exe", "Yeni", Some(("field", "Adres ve arama çubuğu"))), yaz("file:///c:/a"), "http/https dışı");
}

#[test]
fn terminal_komutu_onayi_siradan_degil() {
    let k = guvenli_kit();
    k.engine.confirm_shell("Komut?", "del a.txt", true, &Cancel::default()).unwrap();
    assert!(k.fake.with(|w| w.asked.len() == 1 && !w.asked[0].siradan));
}

#[test]
fn kisayollar() {
    let n = || sahne("oyun.exe", "Oyun", Some(("button", "Tuval")));
    for k in ["alt+f4", "ctrl+w", "ctrl+q", "f2", "ctrl+shift+s", "k"] {
        siradan(n(), tus(k));
    }
    siradan(sahne("chrome.exe", "Haber", Some(("document", "Haber"))), tus("ctrl+w"));
    siradan(sahne("whatsapp.exe", "WhatsApp", Some(("field", "Mesaj yaz"))), tus("shift+enter"));
    for k in ["delete", "shift+delete", "ctrl+delete", "ctrl+shift+delete", "win+r", "win+x", "win", "ctrl+alt+t", "ctrl+shift+esc"] {
        sorulur(n(), tus(k), "onay gerektirir");
    }
    // Tek tus ve Ctrl+D posta kutusunda siler; Gezgin'de taninmayan hicbir kisayol gecmez.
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
    k.fake.with(|w| w.on_confirm = Some(Box::new(|w| w.win(1).exe = "chrome.exe".into())));
    let o = k.go(vec![click(1)]);
    assert!(matches!(err(&o, 0), Error::Stale(_)), "{o:?}");
    assert!(k.fake.sent().is_empty() && k.fake.with(|w| w.asked[0].siradan));
    // Tersi: kullaniciya sorulan is hafiflerse onay gecerlidir.
    let k = sahne("chrome.exe", "Oyun", Some(("button", "")));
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
