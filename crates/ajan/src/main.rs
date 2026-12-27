#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]
//! ajan: masaustu ajani. Cift tiklayinca konsol acmadan dogrudan komut cubugu ile baslar.
//! `ajan mcp` Antigravity ve Claude Code gibi istemciler icindir.
mod acilir;
mod agiz;
mod akis;
mod aliskanlik;
mod aninda;
mod api;
mod araclar;
mod ayarlar;
mod bakim;
mod bakis;
mod baslangic;
mod beceri;
mod bekle;
mod calis;
mod canli;
mod canli_ekran;
mod cekirdek;
mod ders;
mod devam;
mod dikte;
mod dogal;
mod dosya;
mod dosya_birak;
mod gecmis;
mod gorsel;
mod gozcu;
mod goruntu;
mod gpu;
mod dinamik;
mod hafiza;
mod hatirla;
mod hatirlat;
mod hazir;
mod ekran_soz;
mod okunus;
#[cfg(test)]
mod olcum;
mod kasa;
mod kilit;
mod kirp;
mod kisayol;
mod kopru;
mod mesaj;
mod model;
mod notlar;
mod ogrenilen;
mod ogret;
mod ozet;
mod panolar;
mod pencere_duzen;
mod rehber;
mod sabah;
mod secili;
mod ses_ayar;
mod sesli;
mod sesnot;
mod sistem;
mod sohbet;
mod soru;
mod solidworks;
mod sozluk;
mod tablo;
mod tarayici;
mod temizlik;
mod toplu;
mod winhttp;
mod yazi_duzelt;
mod yerel_http;
mod zaman_cizelgesi;
mod zamanla;

use cekirdek::{kur, Secenek};
use motor::ObserveOptions;
use ortak::*;
use std::time::Instant;

/// Platforma uygun uygulama veri ust klasoru (`LOCALAPPDATA` / `~/Library/Application Support` / `~/.local/share`).
pub(crate) fn veri_klasoru_yolu() -> Option<std::path::PathBuf> {
    // Testler kullanicinin gercek kayitlarina ve arama indeksine yazmasin.
    if cfg!(test) {
        return Some(std::env::temp_dir().join(format!("ajan-test-veri-{}", std::process::id())));
    }
    #[cfg(windows)]
    {
        std::env::var_os("LOCALAPPDATA").map(std::path::PathBuf::from)
    }
    #[cfg(target_os = "macos")]
    {
        std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join("Library").join("Application Support"))
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::env::var_os("XDG_DATA_HOME")
            .map(std::path::PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".local").join("share")))
    }
}

/// Tepsiden, sozle ya da `ajan kapat` ile cikilana kadar bekler.
fn cikis_bekle(c: &cekirdek::Cekirdek) -> std::result::Result<(), String> {
    use std::sync::mpsc::RecvTimeoutError;
    let istek = kilit::KapatDinle::yeni();
    loop {
        match c.cikis.recv_timeout(std::time::Duration::from_millis(250)) {
            Err(RecvTimeoutError::Timeout) if istek.geldi() => {
                c.ui.notify("Kapanıyorum.");
                return Ok(());
            }
            Err(RecvTimeoutError::Timeout) => {}
            r => return r.map_err(|x| x.to_string()),
        }
    }
}

const KULLANIM: &str = "kullanim:
  ajan mcp  [--mod deneme|rehber|arka|surus] [--uygulama notepad]
  ajan cubuk [--mod ...] [--uygulama ...]   komut cubugu ve tepsi simgesi
  ajan kapat                                acik Ajan'i duzgunce kapatir
  ajan sohbet [--mod ...] [--uygulama ...]  eller serbest surekli dinleme (sohbet modu)
  ajan gorev \"istek\" [--mod ...] [--uygulama ...]   tek gorevi modele yaptirir
  ajan gecmis [adet]   son gorevleri ve oynatma kayitlarini listeler
  ajan tekrar <no> [--mod ...] [--uygulama ...]     gecmisteki kaydi yeniden oynatir
  ajan ara \"sorgu\"     yerel semantik dosya/not aramasi (yerel GPU / cevrimdisi)
  ajan indeksle        dosya/not arama indeksini yeniler
  ajan oku             ekrandaki metni yerel OCR ile okur
  ajan gor [\"soru\"]    ekrani yerel Vision (veya OCR) ile yorumlar
  ajan sekmeler        acik tarayici sekmelerini (CDP / pencere) listeler
  ajan beceri [...]    kayitli gorev becerilerini listeler/ekler/siler
  ajan not [metin]     not dosyasina hizli not ekler veya son 5 notu gosterir
  ajan rutin [...]     calisma rutinlerini listeler/ekler/siler/baslatir
  ajan hatirlat [...]  yerel hatirlatici/zamanlayici ekler/listeler/siler
  ajan vram [bosalt]   GPU VRAM durumunu gosterir veya bosaltir
  ajan sistem          CPU, RAM, GPU sicaklik, pil ve disk sagligini raporlar
  ajan sesnot          sesli not alir, ozetleyip not dosyasina kaydeder
  ajan sozluk [...]    kisisel ses sozlugu kurallarini listeler/ekler/siler
  ajan kirp [\"soru\"]   fareyle ekran bolgesi kirpip Vision/OCR ile sorar
  ajan panolar [...]   son kopyalanan pano gecmisini listeler / geri kopyalar
  ajan youtube [url]   YouTube videosunu 5 maddede Turkce ozetler
  ajan sayfa [url]     web sayfasini 5 maddede Turkce ozetler
  ajan dosya <yol>     dosya/gorsel/PDF icerigini yerelde analiz eder
  ajan duzenle [...]   klasoru uzantilara gore duzenler (onizle | geri-al)
  ajan gorsel [...]    gorsel donusturur/kucultur (png|jpg|kucult)
  ajan zaman [adet]    eylem zaman cizelgesini gosterir
  ajan geri            son dosya duzenlemesini geri alir
  ajan makro <ad> <no> gecmisteki kaydi beceriye cevirir
  ajan baslangic [...] Windows acilisinda otomatik baslatmayi acar/kapatir
  ajan ses-dene   mikrofonu bir kez dinler, duydugunu yazar
  ajan ses-ayari [olc|atla|sil]  kisa cumleler okutup ses tanimayi senin sesine gore ayarlar
  ajan ayarlar    ayarlar.json dosyasini olusturur ve acar
  ajan kur        Masaustu ve Baslat menusune Ajan kisayolu olusturur
  ajan tani [--hiz] [--uygulama notepad]
Varsayilan mod deneme'dir: hicbir sey tiklanmaz, yazilmaz.";

fn secenekler(args: &[String]) -> std::result::Result<Secenek, String> {
    let mut s = Secenek { mode: Mode::DryRun, only_app: None };
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let deger = it.next().ok_or_else(|| format!("{a} icin deger gerekli"))?;
        match a.as_str() {
            "--mod" => {
                s.mode = match deger.as_str() {
                    "deneme" => Mode::DryRun,
                    "rehber" => Mode::Guide,
                    "arka" => Mode::Background,
                    "surus" => Mode::Drive,
                    d => return Err(format!("bilinmeyen mod: {d}")),
                }
            }
            "--uygulama" if !deger.trim().is_empty() => s.only_app = Some(deger.clone()),
            _ => return Err(format!("bilinmeyen secenek: {a}")),
        }
    }
    if s.mode == Mode::Background && s.only_app.is_none() {
        return Err("arka modu icin --uygulama gerekli".into());
    }
    Ok(s)
}

/// Yalniz sayi ve sure basar; pencere adi ya da icerik basmaz.
fn tani(s: Secenek) -> Result<()> {
    let c = kur(s)?;
    let e = &c.engine;
    println!("nobetci kancalari: calisiyor");
    std::thread::sleep(std::time::Duration::from_millis(200));
    if let Some(y) = ayarlar::Ayarlar::yol() {
        println!("ayarlar: {}", y.display());
    }
    println!("arayuz goruntulerden dislandi: {}", c.ui.capture_excluded());
    println!("kisayol: {}", c.ui.hotkey_error().unwrap_or_else(|| "alindi".into()));
    println!("gorunen pencere: {}", e.windows()?.len());
    for i in 1..=5 {
        let t = Instant::now();
        match e.observe(&ObserveOptions::default()) {
            Ok(o) => println!(
                "bakis {i}: {} ms (ekran {} ms, oge {} ms), {} oge, goruntu {} KB",
                t.elapsed().as_millis(), o.timing.capture_ms, o.timing.list_ms, o.elements.len(),
                o.frame.map_or(0, |f| f.jpeg.len() / 1024)
            ),
            Err(x) => println!("bakis {i}: {x}"),
        }
    }
    Ok(())
}

/// Mikrofonu bir kez dinler ve duydugunu yaziya cevirir. Ses kaydedilmez.
fn ses_dene() -> std::result::Result<(), String> {
    let t = Instant::now();
    let (ayar, mut yer) = (ses_ayar::secili(), None);
    let y = ayar.hazirla(&mut yer)?;
    println!("model yuklendi: {} ms. Simdi konus...", t.elapsed().as_millis());
    let Some(pcm) = ses::kayit::dinle(&ses_ayar::mikrofon_ayari(), &|| false)? else {
        println!("ses duyulmadi");
        return Ok(());
    };
    let t = Instant::now();
    let m = ses_ayar::duyuldu(ayar.cevir(y, &pcm, &std::sync::atomic::AtomicBool::new(false))?);
    println!("{:.1} sn konusma, {} ms'de yaziya cevrildi", pcm.len() as f32 / 16000.0, t.elapsed().as_millis());
    println!("duyulan: {m}");
    if let Some(g) = sesli::duyma_guveni(&m) {
        println!("en zayif sozcugun guveni: %{:.0}", g * 100.0);
    }
    Ok(())
}

/// Masaustu ve Baslat menusune Ajan kisayolu olusturur.
fn kur_kisayol() -> std::result::Result<(), String> {
    #[cfg(windows)]
    {
        let exe = std::env::current_exe().map_err(|e| format!("Program yolu alınamadı: {e}"))?;
        let dizin = exe.parent().ok_or("Ajan çalışma dizini belirlenemedi.")?;
        // Biri basarisiz olsa da digeri denenir.
        let sonuclar = [kisayol::masaustu(), kisayol::programlar()]
            .map(|k| k.and_then(|k| kisayol::olustur(&k.join("Ajan.lnk"), &exe, dizin, None)));
        let hatalar: Vec<String> = sonuclar.into_iter().filter_map(|s| s.err()).collect();
        if !hatalar.is_empty() {
            return Err(format!("Kısayol oluşturulamadı: {}", hatalar.join("; ")));
        }
        println!("Masaüstü ve Başlat menüsüne Ajan kısayolu oluşturuldu.");
        Ok(())
    }
    #[cfg(not(windows))]
    {
        println!("macOS/Unix'te `ajan` ikilisini `/usr/local/bin` veya `/Applications` altından doğrudan çalıştırabilirsiniz.");
        Ok(())
    }
}

fn gecmis_yaz(adet: usize) {
    let liste = gecmis::listele(adet);
    if liste.is_empty() {
        println!("Henüz kayıtlı görev yok.");
        return;
    }
    for (i, k) in liste.iter().enumerate() {
        let oynat = if k.tekrarlanabilir() { " [eylem]" } else { "" };
        println!("{:>2}. [{} · {:.1} sn]{} {} -> {}", i + 1, k.tur, k.sure_ms as f32 / 1000.0, oynat, k.istek, k.sonuc);
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // Terminal komutlarinda cikti gorunsun; cift tikta ya da cubuk/mcp acilisinda siyah konsol acilmaz.
    #[cfg(windows)]
    if !matches!(args.first().map(String::as_str), None | Some("mcp" | "cubuk" | "sohbet")) {
        unsafe {
            let _ = windows::Win32::System::Console::AttachConsole(
                windows::Win32::System::Console::ATTACH_PARENT_PROCESS,
            );
        }
    }
    let sonuc = match args.first().map(String::as_str) {
        // Argumansiz cift tik: dogrudan masaustu uygulamasi (cubuk + tepsi) olarak acilir.
        None => {
            let Some(_tek) = kilit::TekOrnek::al(kilit::VARSAYILAN_AD) else {
                return;
            };
            kilit::ana_ol();
            let s = Secenek { mode: Mode::Drive, only_app: None };
            kur(s).map_err(|x| x.to_string()).and_then(|c| {
                c.isit();
                if ayarlar::Ayarlar::yukle().sohbet_modu {
                    c.sohbet_baslat();
                }
                c.ui.show_bar();
                cikis_bekle(&c)
            })
        }
        // Cubuk gorev yurutuyorsa onun motoru kullanilir; yoksa kendi basina, varsayilan olarak denemede.
        Some("mcp") if args.len() == 1 && kopru::aktar() => std::process::exit(0),
        Some("mcp") => secenekler(&args[1..]).and_then(|s| {
            let c = kur(s).map_err(|x| x.to_string())?;
            if let Some(x) = c.ui.hotkey_error() {
                eprintln!("kisayol alinamadi: {x}");
            }
            let e = c.engine.clone();
            let (tx, bitti) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let _ = tx.send(motor::mcp::serve(e, std::io::stdin(), std::io::stdout()));
            });
            // Istemci kapaninca ya da tepsiden cikilinca biter.
            loop {
                match bitti.recv_timeout(std::time::Duration::from_millis(200)) {
                    Ok(r) => return r.map_err(|x| x.to_string()),
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return Err("sunucu coktu".into()),
                    Err(_) if c.cikis.try_recv().is_ok() => return Ok(()),
                    Err(_) => {}
                }
            }
        }),
        Some("cubuk") => secenekler(&args[1..]).and_then(|s| {
            let Some(_tek) = kilit::TekOrnek::al(kilit::VARSAYILAN_AD) else {
                return Ok(());
            };
            kilit::ana_ol();
            let c = kur(s).map_err(|x| x.to_string())?;
            c.isit();
            if ayarlar::Ayarlar::yukle().sohbet_modu {
                c.sohbet_baslat();
            }
            c.ui.show_bar();
            cikis_bekle(&c)
        }),
        Some("kapat") => kilit::kapat_iste().map(|m| println!("{m}")),
        Some("sohbet") => secenekler(&args[1..]).and_then(|s| {
            let Some(_tek) = kilit::TekOrnek::al(kilit::VARSAYILAN_AD) else {
                return Ok(());
            };
            kilit::ana_ol();
            let c = kur(s).map_err(|x| x.to_string())?;
            c.isit();
            c.ui.show_bar();
            c.sohbet_baslat();
            cikis_bekle(&c)
        }),
        Some("gorev") if args.len() >= 2 => secenekler(&args[2..]).and_then(|s| {
            let c = kur(s).map_err(|x| x.to_string())?;
            let t = Instant::now();
            println!("{}", cekirdek::tek_gorev(&c, &args[1]));
            println!("{:.1} sn", t.elapsed().as_secs_f32());
            Ok(())
        }),
        Some("gecmis") => {
            let adet = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(15);
            gecmis_yaz(adet);
            Ok(())
        }
        Some("tekrar") if args.len() >= 2 => {
            let no: usize = args[1].parse().map_err(|_| "Geçerli bir kayıt numarası ver (ör. `ajan tekrar 1`)".to_string())
                .unwrap_or(0);
            if no == 0 {
                Err("Geçerli bir kayıt numarası ver (ör. `ajan tekrar 1`)".into())
            } else if let Some(k) = gecmis::sec(no) {
                secenekler(&args[2..]).and_then(|s| {
                    if let Some(neden) = k.tekrar_engeli() {
                        return Err(format!("{no} numaralı kayıt tekrarlanamaz: {neden}."));
                    }
                    let c = kur(s).map_err(|x| x.to_string())?;
                    if !k.eylemler.is_empty() {
                        let o = c.engine.observe(&ObserveOptions { image: false, ..Default::default() })
                            .map_err(|x| x.to_string())?;
                        let r = c.engine.act_with(
                            Some(o.id),
                            k.eylemler,
                            &motor::ActOptions { image: false, ..motor::ActOptions::default() },
                        );
                        if let Some(s) = r.steps.iter().find(|s| matches!(s.status, motor::StepStatus::Failed(_) | motor::StepStatus::Skipped)) {
                            return Err(format!("Tekrarlanamadı, {}. adımda kaldı: {}", s.index + 1, s.message));
                        }
                        if r.steps.iter().any(|s| s.status == motor::StepStatus::Planned) {
                            println!("Deneme: {} adım planlandı, hiçbir şeye dokunulmadı.", r.steps.len());
                        } else {
                            println!("Tekrarlandı ({} adım).", r.steps.len());
                        }
                    } else {
                        println!("{}", cekirdek::tek_gorev(&c, &k.istek));
                    }
                    Ok(())
                })
            } else {
                Err(format!("{no} numaralı kayıt bulunamadı."))
            }
        }
        Some("ara") if args.len() >= 2 => {
            let sorgu = args[1..].join(" ");
            let ayar = ayarlar::Ayarlar::yukle();
            println!("{}", hafiza::arama_ozeti(&ayar, &sorgu));
            Ok(())
        }
        Some("indeksle") => {
            let ayar = ayarlar::Ayarlar::yukle();
            hafiza::indeksle(&ayar).map(|s| println!("{s}"))
        }
        Some("oku") => secenekler(&args[1..]).and_then(|s| {
            let c = kur(s).map_err(|x| x.to_string())?;
            goruntu::ekran_ocr(&c.engine).map(|m| println!("{m}"))
        }),
        Some("gor") => {
            let soru = args[1..].join(" ");
            let s = Secenek { mode: Mode::DryRun, only_app: None };
            kur(s).map_err(|x| x.to_string()).and_then(|c| {
                let ayar = ayarlar::Ayarlar::yukle();
                goruntu::yerel_gor(&c.engine, &ayar, &soru).map(|m| println!("{m}"))
            })
        }
        Some("sekmeler") => {
            let s = Secenek { mode: Mode::DryRun, only_app: None };
            kur(s).map_err(|x| x.to_string()).map(|c| println!("{}", tarayici::sekmeler_ozet(&c.engine)))
        }
        Some("beceri") => {
            let arg = args[1..].join(" ");
            println!("{}", beceri::komut_isle(&arg));
            Ok(())
        }
        Some("not") => {
            let arg = args[1..].join(" ");
            println!("{}", notlar::not_komut_isle(&arg));
            Ok(())
        }
        Some("rutin") => {
            let arg = args[1..].join(" ");
            println!("{}", notlar::rutin_komut_isle(&arg));
            Ok(())
        }
        Some("hatirlat") => {
            let arg = args[1..].join(" ");
            println!("{}", hatirlat::komut_isle(&arg));
            Ok(())
        }
        Some("vram") => {
            let arg = args[1..].join(" ");
            let ayar = ayarlar::Ayarlar::yukle();
            println!("{}", gpu::komut_isle(&ayar.ollama_url, &arg));
            Ok(())
        }
        Some("sistem") => {
            println!("{}", sistem::rapor());
            Ok(())
        }
        Some("sesnot") => {
            let a = ayarlar::Ayarlar::yukle();
            sesnot::kaydet_sesli_not(&a.ollama_url, &a.ollama_model, &|| false, &|s| eprintln!("{s}"), &sesnot::TEK)
                .map(|m| println!("{m}"))
        }
        Some("sozluk") => {
            println!("{}", sozluk::komut_isle(&args[1..].join(" ")));
            Ok(())
        }
        Some("kirp") => {
            let soru = args[1..].join(" ");
            let ayar = ayarlar::Ayarlar::yukle();
            kirp::kirp_ve_sor(&ayar, &soru).map(|m| println!("{m}"))
        }
        Some("panolar") => {
            println!("{}", panolar::komut_isle(&args[1..].join(" ")));
            Ok(())
        }
        Some("youtube" | "sayfa") => {
            let a = ayarlar::Ayarlar::yukle();
            let g = if args[0] == "youtube" && args.len() == 1 {
                "youtube".into()
            } else {
                args[1..].join(" ")
            };
            ozet::ozetle(&a, &g).map(|m| println!("{m}"))
        }
        Some("dosya") if args.len() >= 2 => {
            let a = ayarlar::Ayarlar::yukle();
            dosya_birak::dosya_incele(&a, &args[1], &args[2..].join(" ")).map(|m| println!("{m}"))
        }
        Some("duzenle") => {
            println!("{}", araclar::duzenle_komut_isle(&args[1..].join(" ")));
            Ok(())
        }
        Some("gorsel") => {
            println!("{}", araclar::gorsel_komut_isle(&args[1..].join(" ")));
            Ok(())
        }
        Some("zaman") => {
            let adet = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(12);
            println!("{}", zaman_cizelgesi::zaman_cizelgesi(adet));
            Ok(())
        }
        Some("geri") => {
            println!("{}", zaman_cizelgesi::geri_al());
            Ok(())
        }
        Some("makro") => {
            println!("{}", zaman_cizelgesi::makro_olustur(&args[1..].join(" ")));
            Ok(())
        }
        Some("baslangic") => {
            println!("{}", baslangic::komut_isle(&args[1..].join(" ")));
            Ok(())
        }
        Some("ses-dene") => ses_dene(),
        Some("ses-ayari") => ses_ayar::terminal(&args[1..].join(" ")).map(|m| println!("{m}")),
        Some("ayarlar") => ayarlar::Ayarlar::ac().map(|p| println!("Ayarlar açıldı: {}", p.display())),
        Some("kur") => kur_kisayol(),
        Some("tani") => {
            let hiz = args[1..].iter().any(|a| a == "--hiz");
            let kalan: Vec<String> = args[1..].iter().filter(|a| a.as_str() != "--hiz").cloned().collect();
            secenekler(&kalan).and_then(|s| {
                if hiz {
                    let c = kur(s).map_err(|x| x.to_string())?;
                    println!("{}", temizlik::hiz_profili(&c.engine, &ayarlar::Ayarlar::yukle()));
                    Ok(())
                } else {
                    tani(s).map_err(|x| x.to_string())
                }
            })
        }
        _ => Err(KULLANIM.into()),
    };
    if let Err(x) = sonuc {
        eprintln!("{x}");
        std::process::exit(2);
    }
}
