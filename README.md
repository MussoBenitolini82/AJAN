# AJAN

Yerel GPU (Ollama + Whisper), sıfır-disk RAM içi OCR, hızlı masaüstü otomasyonu ve MCP sunucusu özelliklerini tek bir hafif Rust uygulamasında birleştiren masaüstü yapay zeka ajanı.

> Local-first desktop AI agent written in Rust with hybrid LLM routing (Ollama / Claude / Gemini), GPU-accelerated Whisper speech-to-text, in-memory OCR, desktop control, and MCP server support.

## Öne Çıkan Özellikler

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

## Görünüm

Windows'ta Ajan, işi yokken ekranda durmaz. Çağrılınca ya da çalışırken üst kenardan küçük bir **dinamik ada** olarak iner.

![Dinamik ada: dinliyor, çalışıyor, bitti ve cevap halleri; solda siyah, sağda cam görünüm](belgeler/gorsel/ada.png)

![Sohbet penceresi; solda siyah, sağda cam görünüm](belgeler/gorsel/sohbet.png)

Görseller örnek yazılarla, Ajan'ın kendi çiziminden hazırlandı; cam görünümün tonu arkasındaki pencereye göre değişir.

| Tuş | Ne yapar |
|---|---|
| Sağ Ctrl'yi yarım saniye tut | Dinler; bırakınca ya da susunca işe başlar |
| Sağ Ctrl'ye iki kez bas | Sürekli dinlemeyi açar, kapatır |
| Ctrl+Alt+Boşluk | Sohbeti açar |
| Esc | Dinlemekten vazgeçer |

Ayarlar → Görünüm: **siyah ada**, **cam ada** ya da **eski çubuk**.

## Kurulum ve Derleme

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
├── arayuz/     # Masaüstü arayüzü (WebView2 Acrylic + skydive.html)
├── ses/        # Mikrofon kaydı, VAD, yeniden örnekleme ve Whisper bağlayıcısı
└── ajan/       # Ana uygulama, LLM/Ollama istemcisi, hafıza ve slash komutları
```

## Testler

```bash
cargo test --workspace
```

## Lisans

Bu proje [MIT Lisansı](LICENSE) ile lisanslanmıştır. Üçüncü taraf lisans ve atıflar için [UCUNCU_TARAF.md](UCUNCU_TARAF.md) ve `lisanslar/` klasörüne bakın.
