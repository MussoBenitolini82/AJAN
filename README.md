<div align="center">

<a href="https://mussobenitolini82.github.io/AJAN/"><img src="belgeler/gorsel/kapak.png" alt="Ajan: Söyle, bilgisayarında yapsın." width="100%"></a>

<br><br>

[![İndir](https://img.shields.io/badge/Windows%20için%20indir-6d5efc?style=for-the-badge)](https://github.com/MussoBenitolini82/AJAN/releases/latest)
[![Tarayıcıda dene](https://img.shields.io/badge/Tarayıcıda%20dene-0ea5e9?style=for-the-badge)](https://mussobenitolini82.github.io/AJAN/)

[![CI](https://github.com/MussoBenitolini82/AJAN/actions/workflows/ci.yml/badge.svg)](https://github.com/MussoBenitolini82/AJAN/actions/workflows/ci.yml)
![Rust](https://img.shields.io/badge/Rust-2021-c08bff)
![Windows 10 ve 11](https://img.shields.io/badge/Windows-10%20%7C%2011-6cc6ff)
[![MIT](https://img.shields.io/badge/lisans-MIT-7ff0d6)](LICENSE)

**[Kurulum](#kurulum-windows)** · **[Neler yapar](#neler-yapar)** · **[Görünüm](#görünüm)** · **[Kaynaktan derleme](#kaynaktan-derleme)** · **[Tüm özellikler](belgeler/OZELLIKLER.md)**

</div>

Ajan, Windows bilgisayarını konuşarak ya da yazarak kullanmanı sağlayan masaüstü yardımcısıdır. Sık işleri kendisi hemen yapar; geri kalanını Claude, Gemini ya da bilgisayarındaki yerel bir modelle çözer.

> *Ajan is a Turkish-first, open-source desktop AI agent for Windows, written in Rust: local speech recognition, natural voice replies, and safe on-screen control.*

<img src="belgeler/gorsel/nasil.png" alt="Söylersin, anlar, yapar, sorar" width="100%">

## Neler yapar

| | Söyle | Ne olur |
|:---:|---|---|
| 🎵 | “YouTube'da lofi aç” | Videoyu bulur, açar |
| ✍️ | “Not Defteri'ne şunu yaz: yarın 10'da toplantı” | Açar ve yazar |
| 🌐 | “Bu sayfayı özetle” | Açık sayfayı okur, kısaca anlatır |
| 👀 | “Bu sayfada stok gelince haber ver” | Sayfayı izler, değişince söyler |
| 📐 | “100x60x10 plaka çiz” | SolidWorks'te çizer, ölçüsünü denetler |
| ⏰ | “İndirme bitince bilgisayarı uyut” | Bekler, sonra uyutur |
| 🎙️ | “Canlı konuşalım” | Karşılıklı konuşursun, sesli cevap verir |

## Görünüm

İşi yokken ekranda durmaz. Çağırınca ya da çalışırken üst kenardan küçük bir **dinamik ada** iner.

<div align="center">
<img src="belgeler/gorsel/ada.gif" alt="Dinamik ada dinlerken, çalışırken ve iş bitince" width="760">
</div>

<table>
<tr>
<td width="50%"><img src="belgeler/gorsel/ada.png" alt="Adanın dinliyor, çalışıyor, bitti ve cevap halleri; siyah ve cam"></td>
<td width="50%"><img src="belgeler/gorsel/sohbet.png" alt="Sohbet penceresi; siyah ve cam"></td>
</tr>
<tr>
<td align="center"><b>Ada</b> · siyah ya da cam</td>
<td align="center"><b>Sohbet</b> · yazarak konuşmak için</td>
</tr>
</table>

<sub>Ada ve sohbet görselleri örnek yazılarla, Ajan'ın kendi çiziminden hazırlandı.</sub>

| Tuş | Ne yapar |
|---|---|
| <kbd>Sağ Ctrl</kbd> yarım saniye tut | Dinler; bırakınca ya da susunca işe başlar |
| <kbd>Sağ Ctrl</kbd> iki kez | Sürekli dinlemeyi açar, kapatır |
| <kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>Boşluk</kbd> | Sohbeti açar |
| <kbd>Esc</kbd> | Dinlemekten vazgeçer |

## Güvenlik ve gizlilik

- **Sesin bilgisayarında kalır.** Konuşmayı yazıya çevirme ve sesli cevap internetsiz çalışır.
- **Önemli işte sorar.** Ödeme, silme, kurulum ve parola adımları her zaman onayını bekler.
- **Kontrol sende.** Fareye dokunduğunda bekler; iki kez <kbd>Esc</kbd> hemen durdurur.
- Bir isteği Claude ya da Gemini ile yaparken istek ve gereken ekran bilgisi o servise gider.

## Kurulum (Windows)

1. [Son sürümden](https://github.com/MussoBenitolini82/AJAN/releases/latest) `Ajan-Kurulum-….exe` dosyasını indir.
2. Çift tıkla, kur. Yönetici izni, Python ya da Rust gerekmez.
3. [Claude Code](https://claude.com/claude-code)'u kur, terminalde bir kez `claude` yazıp giriş yap. Açık uçlu işler için gerekir; hazır komutlar onsuz da çalışır.

| | |
|---|---|
| **Sistem** | Windows 10 (2004) ya da 11, 64 bit |
| **Disk** | Yaklaşık 2,5 GB; indirme yaklaşık 1 GB |
| **Ekran kartı** | NVIDIA önerilir. Yoksa konuşma işlemciyle çözülür: kısa bir cümle yaklaşık 10 saniye sürebilir |
| **Kaldırma** | Ayarlar → Uygulamalar → Ajan. Ayarların `%LOCALAPPDATA%\Ajan` klasöründe kalır |

> [!NOTE]
> Kurucu dijital olarak imzalı değil; Windows “bilinmeyen yayımcı” uyarısı gösterebilir. İstersen kaynaktan kendin derleyebilirsin.

<details>
<summary><b>Teknik özellikler</b></summary>

<br>

- **Hibrit & Yerel LLM Motoru:** Yerel [Ollama](https://ollama.com) (`qwen3:4b`, `qwen3:8b`, `qwen2.5vl:7b`, `nomic-embed-text`), OpenAI uyumlu API'ler, Claude ve Gemini desteği. Saf Rust `TcpStream` keep-alive ve NDJSON canlı token akışı.
- **Güvenli Masaüstü Kontrolü:** Risk değerlendirme katmanı (`guvenlik`), kullanıcı onay kartları, fiziksel girdi nöbetçisi ve durdurma anahtarı.
- **Sesle Kontrol (`ses`):** `whisper.cpp` üzerinden GPU destekli (Windows: CUDA, macOS: Metal) konuşma tanıma, uyandırma sözcüğü, sürekli dinleme (sohbet modu), kişisel ses sözlüğü (`/sozluk`) ve 15 dk boşta VRAM uykusu.
- **Hızlı Ekran Algılama:**
  - Windows: **DXGI Desktop Duplication** (GPU kare yakalama, GDI yedekli) + **Saf Rust WinRT OCR** (`/oku`, sıfır PowerShell / sıfır disk).
  - Sıfır-disk RAM içi kırpma ve görsel soru-cevap (`/kirp`, `/gor`).
- **Yerel Semantik Dosya Arama:** İkili vektör indeksi (`AJIX\x01`), L2-normalize 8'li nokta çarpım ve paralel dosya okuma (`/indeksle`, `/ara`, `/ac`).
- **Üretkenlik Komutları:**
  - `/not`, `/sesnot`, `/rutin`, `/hatirlat`, `/panolar`, `/beceri`, `/makro`
  - `/youtube`, `/sayfa`, `/dosya`, `/duzenle`, `/gorsel`, `/rehber`, `/cevir`, `/ozetle`, `/acikla`
  - `/sistem`, `/vram`, `/vram bosalt`, `/zaman`, `/geri`, `/hiz`
- **Cam Arayüz & MCP:** Windows 11 Acrylic WebView2 komut çubuğu, mini sohbet balonu, akıllı bağlam çipleri ve `ajan mcp` ile harici istemci (Claude Code vb.) desteği.

</details>

## Kaynaktan Derleme

### Gereksinimler

- Rust (stable, `2021` edition)
- İsteğe bağlı: Yerel modeller için [Ollama](https://ollama.com)
- İsteğe bağlı: Ses tanıma için `whisper.cpp` modeli (`ggml-large-v3-turbo.bin` veya `ggml-large-v3-turbo-q5_0.bin`)
- İsteğe bağlı: Doğal Türkçe ses için `modeller/ema`: [EMA Lightning](https://huggingface.co/canberkkkkkk/ema-lightning) dosyaları (`ema.pt`, `decoder.pt`), `cmudict.dict` ve içinde `ema-lightning` kurulu bir Python ortamı (`ortam`)

### Windows Derleme

```powershell
cargo build --release -p ajan
```

Çıktı: `target\release\ajan.exe`

Çalıştırma seçenekleri:
```powershell
ajan.exe                # Komut çubuğu ve sistem tepsisi
ajan.exe tani --hiz     # Ekran yakalama, OCR, UIA, Ollama, indeks ve Whisper hız ölçümü
ajan.exe oku            # Yerel WinRT OCR ile ekrandaki metni okur
ajan.exe mcp            # MCP sunucu modu
```

Ses DLL'i derlemek için `ses-dll\derle.bat` betiğine bakabilirsiniz.

Tek dosyalık kurucuyu `paketle.ps1` üretir (Inno Setup 6 ister); gereken dosyalar betiğin başında yazar. NVIDIA kartı olmayan bilgisayarlar için işlemci hızlandırmasını `ses-dll\derle_cpu.bat` derler.

### macOS Derleme (Apple Silicon / Intel)

```bash
cargo build --release -p ajan
```

Çıktı: `target/release/ajan`

- Ekran yakalama ve girdi kontrolü: `CoreGraphics` + `screencapture`
- Pencere ve erişilebilirlik öğeleri: `System Events` (Accessibility)
- Yerel OCR (`/oku`): **Apple Vision** (`VNRecognizeTextRequest`)
- Metal GPU Whisper kütüphanesi (isteğe bağlı):
  ```bash
  ./ses-dll/derle_macos.sh
  ```
- İlk çalıştırmada macOS **Erişilebilirlik (Accessibility)**, **Ekran Kaydı (Screen Recording)** ve **Mikrofon** izinlerini isteyecektir.

### CI (GitHub Actions)

`.github/workflows/ci.yml` her `push` ve `pull_request` işleminde hem **`windows-latest` (MSVC)** hem **`macos-14` (Apple Silicon)** üzerinde test ve release derlemesi çalıştırır.

## Yapılandırma

Ayarlar `%LOCALAPPDATA%\Ajan\ayarlar.json` dosyasında tutulur (`ajan ayarlar` ile açılır).

- API anahtarları için ortam değişkenleri: `OPENAI_API_KEY`, `GEMINI_API_KEY`
- Özel not klasörü (isteğe bağlı): `AJAN_NOT_KLASORU`
- Özel Whisper model yolu (isteğe bağlı): `AJAN_WHISPER_MODEL`
- Özel EMA klasörü (isteğe bağlı): `AJAN_EMA`
- Ses modelinin boşta bırakılma süresi: ayarlarda `ses_bosta_dk` (dakika, varsayılan 10; 0 hiç bırakmaz)
- Özel Ollama model dizini (isteğe bağlı): `OLLAMA_MODELS`

### Dinamik GPU belleği

Windows'ta yerel Ollama kullanıyorsan ayarlardan açılışta yüklemeyi, bellekte tutmayı ve GPU yükünde modele ara vermeyi aç. Ajan'ı yeniden başlat. Özellik ilk NVIDIA kartını sürücünün NVML kitaplığıyla izler. Kart desteklenmiyorsa normal ön yükleme çalışır.

Ajan saniyede bir GPU yükünü, bellek etkinliğini, boş alanı ve video kodlama ile çözmeyi kontrol eder. Uygulama adı önemli değildir. GPU yükü %85'e ulaştığında veya boş alan 96 MiB altına düştüğünde ilk ölçümde yer açar. %55 ve üzeri GPU yükü, %40 ve üzeri bellek etkinliği, video çalışması veya 192 MiB altında boş alan iki ölçüm sürerse de yer açar. Devam eden yerel yanıtın bitmesini bekler. Otomatik boşaltma yalnızca seçili sohbet modelini etkiler.

GPU yükü %46'nın, bellek etkinliği %30'un altına inip video işi durduğunda 12 sakin ölçümden sonra arka planda yüklemeyi başlatır. Kısa yük artışları bu süreyi uzatabilir. Windows masaüstü önbelleğinin geri alınabilmesini hesaba katarak model boyutunun en az %75'i kadar boş alana ek olarak 256 MiB ister. Model boyutundan en fazla 1,25 GiB düşük bir eşiğe izin verir. Model hazır olana kadar yükleme süresi de geçer.

Doğrudan komutlar çalışmayı sürdürür. Hibrit kipte yerel modele ara verilirken sohbet seçili ana sağlayıcıya gidebilir. Yalnızca yerel işlem istiyorsan sağlayıcı olarak Ollama'yı seç. Açıkça istenen yerel görev modeli yeniden yükleyebilir.

Komut çubuğunda `/vram` durumu gösterir. `/vram bosalt` tüm Ollama modellerini boşaltır ve dinamik yönetimde otomatik yüklemeyi duraklatır. `/vram otomatik` ile izlemeyi sürdür.

## Mimari

```text
crates/
├── ortak/      # Platformdan bağımsız temel tipler ve trait'ler
├── motor/      # Gözlem -> risk -> onay -> eylem döngüsü ve MCP sunucusu
├── guvenlik/   # Risk analizi, gizli veri/API anahtarı maskeleme
├── karar/      # Hızlı / güçlü model ve ekran bağlamı yönlendirmesi
├── komut/      # 50 ms sıfır-LLM anında komut ayrıştırıcısı
├── giris/      # Ekran yakalama (DXGI/GDI), girdi enjeksiyonu ve nöbetçi kancalar
├── ogeler/     # Pencere yönetimi, UI Automation / Accessibility ve uygulama açma
├── arayuz/     # Masaüstü arayüzü (WebView2 Acrylic + sayfa.html)
├── ses/        # Mikrofon kaydı, VAD, yeniden örnekleme ve Whisper bağlayıcısı
└── ajan/       # Ana uygulama, LLM/Ollama istemcisi, hafıza ve slash komutları
```

## Testler

```bash
cargo test --workspace
```

## Lisans

Bu proje [MIT Lisansı](LICENSE) ile lisanslanmıştır. Üçüncü taraf lisans ve atıflar için [UCUNCU_TARAF.md](UCUNCU_TARAF.md) ve `lisanslar/` klasörüne bakın.
