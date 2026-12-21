# Özellik listesi (yalnız Windows)
Durum: [ ] yok · [~] yazıldı, masaüstünde denenmedi · [x] denendi

## Dalga 1: çekirdek
- [x] Ekran: GDI, monitör seçimi, tek pencere, küçültme, değişmeyen kareyi göndermeme
- [x] Fare/klavye: tıklama, çift/sağ tık, yazma (Türkçe), kısayol, kaydırma, sürükleme
- [x] Fareye dokununca duraklama, iki kez Esc ile durma
- [x] Öğeler: numaralı liste, arka planda basma, değer yazma, hedefi yeniden doğrulama
- [x] Modlar: deneme, rehber, arka plan, sürüş
- [x] Risk kapısı ve yerel onay
- [~] Modelsiz anında komutlar (Türkçe/İngilizce), "biraz daha", kayıtlı iş akışları
- [x] MCP sunucusu (Antigravity, Claude Code)
## Dalga 2: arayüz ve ses
- [x] Onay penceresi, komut çubuğu, genel kısayol, tepsi simgesi
- [~] Hedef gösterme, numara etiketleri, ekrana çizim (kutu, ok, yazı)
- [~] Yerel Türkçe konuşma tanıma (whisper.cpp), yerel sinir ağı sesli cevap (Piper + SAPI yedek), "dur" komutu, basılı tutup konuşma, sürekli dinleme (`ajan sohbet` / tepsi menüsü) + uyandırma sözcüğü
- [~] Ayarlar (`ayarlar.json`), açılışta başlatma, kısayol kurulumu (`ajan kur`), tanılama (`tani`), süre ölçümü (`sure.jsonl`), oynatma kaydı (`ajan gecmis` / `ajan tekrar`)
## Dalga 3: modeller
- [x] Komut çubuğundan Claude Code (süreç açık tutma destekli) ve Antigravity (`agy`) ile iş yürütme
- [~] Yerel Ollama (`ollama:`), OpenAI uyumlu (`api:` — LM Studio, OpenRouter, DeepSeek) ve Gemini REST API (`gemini-api:`)
- [ ] Canlı ses+ekran (Gemini Live — ayrı API anahtarı gerektirir; yerine API'siz sürekli sohbet modu eklendi)
## Kapsam dışı
macOS/Linux, ChatGPT girişi (abonelik yok), 74 dil, kendini güncelleme, CUDA fare modeli.

## Süre hedefleri (release, p50)
Ekran yakalama+JPEG ≤ 60 ms · öğe listesi ≤ 150 ms · anında komut kararı ≤ 1 ms · tıklama gönderme ≤ 20 ms · durdurma ≤ 30 ms. Model süresi buna dahil değildir.
