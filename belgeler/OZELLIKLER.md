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
## Dalga 4: ders ve proje
Bu özelliklerin modele giden metni araçsız gönderilir; not, PDF ve ders dökümü talimat sayılmaz.
- [~] `/kasa <soru>`: nottan kaynağıyla cevap (`kasa_klasoru` ayarı) · `/sabah`: yaklaşan sınavlar, hatırlatıcılar, yarım işler; günde bir kez kendiliğinden (`sabah_ozeti`)
- [x] `/` yazmadan kullanım: net cümleler doğrudan (`dogal.rs`), kalanı modelin seçimiyle açılır; uyutma, kapatma ve ses kaydı modelin seçimiyse onay ister
- [~] `/calis lineer 10` ya da "beni lineerden çalıştır": dosyayı kendisi bulur (yol da verilebilir), soru sorar, cevabı denetler, yanlışları 1-3-7-16 gün sonra yineler (`/calis tekrar`); taranmış ya da el yazısı PDF'in sayfalarını Claude'a okutup saklar (her çalışmada en çok 12 yeni sayfa)
- [~] Ajan'ın kendi ayarları, geçmişi, teması, klasör düzenleme ve görsel dönüştürme normal cümleyle: "ajan ayarlarını aç", "geçmişi göster", "koyu temaya geç", "indirilenleri düzenle" (önce planı gösterip sorar), "tatil.png'yi jpg yap"
- [~] `/ders` … `/ders bitir`: çalan sesi yazıya döker, zaman damgalı not çıkarır; ses kaydı saklanmaz
- [~] `/bekle indirme bitince uyut`: indirme, program, işlemci ya da dosyayı bekler; uyutma ve kapatma geri sayımlıdır
- [x] `/ciz 100x60x10 plaka, köşeler R5`: SolidWorks'te yeni belgeye çizer, hacim ve ölçüyü geri okuyup doğrular
## Dalga 5: günlük işler
- [~] `/ogret` … `/ogret bitir <ad>`: gösterilen işi kaydeder, `/ogret yap <ad>` tekrarlar; parolalar tuş kaydından alınmaz, ilk çalıştırmada Windows kimlik penceresinde sorulup Kimlik Bilgileri Yöneticisi'nde saklanır ve yazmadan önce alan/site (`https`) doğrulanır; banka, kart, CVV ve tek kullanımlık kod alanları kullanıcıya bırakılır; öbür yazılar `ogretilenler.json` içinde düz metindir
- [~] `/zamanla her cuma 18:00 <iş>`: iş yalnız Ajan açıkken yapılır; zamanlanmış iş yeni iş kuramaz
- [~] `/duzelt <yönerge>`: seçili yazıyı yeniden yazıp yerine koyar (yalnız sürüş modu)
- [~] `/toplu pdf|ad|tasi|kopyala|resim`: önce planı gösterip sorar, `/geri` ya da `/toplu geri` geri alır
- [~] `/tablo [kirp|"dosya"]`: tabloyu `Belgeler\Ajan Tablolar` altında .xlsx yapar, toplamları denetler (yalnız Claude)
- [~] `/bakim`, `/bakim disk C:`, `/bakim temizle`: yavaşlık ve disk raporu; 7 günden eski geçici dosyaları onayla Geri Dönüşüm Kutusu'na taşır
## Kapsam dışı
macOS/Linux, ChatGPT girişi (abonelik yok), 74 dil, kendini güncelleme, CUDA fare modeli.

## Süre hedefleri (release, p50)
Ekran yakalama+JPEG ≤ 60 ms · öğe listesi ≤ 150 ms · anında komut kararı ≤ 1 ms · tıklama gönderme ≤ 20 ms · durdurma ≤ 30 ms. Model süresi buna dahil değildir.
