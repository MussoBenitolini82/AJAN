# Özellik listesi (yalnız Windows)
Durum: [ ] yok · [~] yazıldı, masaüstünde denenmedi · [x] denendi

## Dalga 1: çekirdek
- [x] Ekran: GDI, monitör seçimi, tek pencere, küçültme, değişmeyen kareyi göndermeme
- [x] Fare/klavye: tıklama, çift/sağ tık, yazma (Türkçe), kısayol, kaydırma, sürükleme
- [x] Fareye dokununca duraklama, iki kez Esc ile durma
- [x] Öğeler: numaralı liste, arka planda basma, değer yazma, hedefi yeniden doğrulama
- [x] Modlar: deneme, rehber, arka plan, sürüş
- [x] Risk kapısı ve yerel onay; ilk açılışta tek seferlik izin kartı (`onaysiz_calis` / `ilk_izin_soruldu` ayarı, `/ayarlar`'dan değiştirilebilir; izin tıklama, yazma, kısayol, pencere kapatma, uygulama/site/dosya açma ve istenen mesajı gönderme gibi olağan işleri kapsar; banka/ödeme, satın alma, silme, kaldırma, kurulum, yayınlama, riskli terminal komutu, program indirme ve gizli kod alanı her zaman sorulur; parola alanı ve yönetici pencereleri engellidir)
- [~] Modelsiz anında komutlar (Türkçe/İngilizce), "biraz daha", kayıtlı iş akışları
- [x] MCP sunucusu (Antigravity, Claude Code)
## Dalga 2: arayüz ve ses
- [x] Onay penceresi, komut çubuğu, genel kısayol, tepsi simgesi
- [~] Hedef gösterme, numara etiketleri, ekrana çizim (kutu, ok, yazı)
- [~] Yerel Türkçe konuşma tanıma (whisper.cpp), yerel sinir ağı sesli cevap (EMA Lightning, İngilizce sözcükler okunuşuyla; Piper + SAPI yedek), "dur" komutu, basılı tutup konuşma, sürekli dinleme (`ajan sohbet` / tepsi menüsü) + uyandırma sözcüğü
- [~] İş sürerken sesle yönetme (sürekli dinleme açıkken): "dur" işi durdurur, "Ajan, …" (ya da ayardaki uyandırma sözcüğü) süren işi kesip yenisine geçer; başka konuşma yok sayılır, sesle onay verilemez. Tek tık dinlemede ikinci tık sözü bitirip yazıya çevirir
- [~] Dikte: "yazmaya başla" ile "bitti" arasında söylenen, Claude'suz öndeki yazı alanına yazılır; "yeni satır", "yeni paragraf", "son cümleyi sil". Başka pencereye geçilince bekler ("buraya yaz" ile yeni yere geçer), hiçbir şeyi göndermez; parola, banka, terminal ve yönetici pencerelerine yazmaz; bir dakika ses gelmezse kapanır
- [~] Ayarlar (`ayarlar.json`), açılışta başlatma, kısayol kurulumu (`ajan kur`), tanılama (`tani`), süre ölçümü (`sure.jsonl`), oynatma kaydı (`ajan gecmis` / `ajan tekrar`)
## Dalga 3: modeller
- [x] Komut çubuğundan Claude Code (süreç açık tutma destekli) ve Antigravity (`agy`) ile iş yürütme
- [~] Kaldığı yerden devam: fareye ya da klavyeye dokununca iş 10 dakika saklanır, “devam et” sürdürür; yazılan metin ikinci kez yazılmaz, gidip gitmediği belirsiz mesaj sorulur
- [~] Sesle söylenen mesaj iyi duyulmadıysa göndermeden önce gösterilir: “evet” gönderir, “hayır” vazgeçer, “hayır, … yaz” değiştirir
- [~] Model seçimi ayarlar penceresinde: hızlı işler (varsayılan Sonnet 5.6), zor işler (varsayılan Opus 5.6); değişince bekleyen Claude süreci yenilenir
- [~] Günlük masaüstü işleri hızlı modele gider; takılırsa güçlü model yapılmış adımları bilerek devralır. Balonda adımın hedefi görünür, yazılan metin görünmez
- [~] Tekrar freni: model aynı ekranda iki kez işe yaramayan adımı (ya da iki ekran arasında dönen döngüyü) üçüncü kez gönderemez, art arda 6 ilerlemesiz adımda durur; gönderilmiş mesaj aynı işte ikinci kez gitmez, emin olunamazsa sorulur ("iki kez gönder" denirse serbest). Sonucu görülmeyen işte cevabın sonuna "Sonucu ekranda doğrulayamadım; bir bakar mısın?" eklenir
- [~] Cümlede açılacak uygulama netse model beklenmeden öne getirilir (yalnız sürüş modu)
- [~] Yerel Ollama (`ollama:`), OpenAI uyumlu (`api:` — LM Studio, OpenRouter, DeepSeek) ve Gemini REST API (`gemini-api:`)
- [~] Canlı konuşma (`/sohbet`, "canlı konuşalım", sağ Ctrl iki kez): cevap ilk cümlesi hazır olunca okunur, bitmiş cümlede uzun sessizlik beklenmez. Kulaklıkta konuşunca Ajan susup dinler; hoparlörde yalnız "dur" ya da "sus" keser. "Sesli cevabı kapat" yalnız yazar Sağ Ctrl basılı tutularak ya da mikrofon düğmesiyle sorulan da sesli cevaplanır; yazarak sorulan sessizdir.
- [~] Ekran izleme (`/izle`): "ekranımı izle" hata yazısını Claude'suz yakalar; "bu sayfada stok gelince haber ver" öndeki pencereye bağlanır, yazı değişince Claude'a sorar (en çok 3 saat, 60 soru). Banka, parola ve yönetici pencereleri okunmaz; adada turkuaz çizgi durur, "izlemeyi bırak" bitirir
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
- [x] Son çizimi sesle değiştirme (Claude'suz): "ortasına 8 mm delik aç", "köşelere 6 mm delik, kenardan 10", "kalınlığını 15 yap", "çizimi geri al", "STL olarak kaydet" (`Belgeler\Ajan\Çizimler`)
- [x] Son çizim Ajan kapanıp açılsa da 30 gün hatırlanır (`son_cizim.json`): "parçanın ortasına 9 mm delik aç". Parça SolidWorks'te kapandıysa yeniden çizilir
- [x] Tek cümlede birkaç çizim değişikliği: "kalınlığını 15 yap ve ortasına 8 mm delik aç, köşeleri 5 yuvarla". Bir kez çizilir, tek "geri al" ile döner; biri bile anlaşılmazsa hiçbiri uygulanmaz
- [x] SolidWorks temel adımları (Claude'suz): "yeni parça aç" (montaj, teknik resim), "ön düzlemi seç", "ön düzlemde sketch aç", "çizgi aracını seç" (daire, dikdörtgen, yay), "sketch'i bitir". SolidWorks öndeyken ya da cümlede sketch/düzlem/SolidWorks geçince
## Dalga 5: günlük işler
- [x] "Spotify'da Tarkan Kuzu Kuzu çal" (Claude'suz): arar, ilk sonucu çalar, çalanı pencere başlığından doğrular. "Müziği duraklat / devam ettir" Spotify'da da çalışır
- [~] "Tam ekran yap", "videoyu büyüt", "tam ekrandan çık" (Claude'suz): öndeki tarayıcı, VLC ya da Medya Oynatıcı. Video sayfasında videoyu, başka sayfada tarayıcıyı büyütür; olduğunu pencereden doğrular, tanımadığı programda işi Claude'a bırakır
- [~] Bozuk duyulan uygulama adı okunuşundan bulunur ("SolidOrg Saç" → SolidWorks aç; kurulu uygulamalar dahil); emin değilse "… açayım mı?" diye sorar
- [~] Ekrana göre dinleme (`ekrana_gore`, kapalı gelir; "ekrana göre dinlemeyi aç"): sesle söylenen bozuk düğme, menü ve sekme adı öndeki pencerenin adlarıyla düzeltilir ("skeçe tıkla" → Sketch'e tıkla); emin değilse ya da ad riskliyse sorar
- [~] "Hayır, … dedim": doğrusunu yapar, okunuşu yakınsa öğrenir (mesaj cümlelerinden öğrenmez). "Son öğrendiğini unut", "neler öğrendin"
- [~] Claude'un düzeltmesinden öğrenme: sesli istekte çözülen yanlış söz iki kez gelirse ya da "bunu öğren" denirse sözlüğe girer (mesaj isteklerinden öğrenmez). "Müziği hep Spotify'dan aç, bunu öğren": söz aynen saklanır (`ogrenilen.json`), ilgili istekte modele verilir; parola ve uzun numara saklanmaz. "Öğrendiğin her şeyi unut" yalnız bunları siler
- [x] "Ajan'ı kapat" ya da `ajan kapat`: düzgün kapanır
- [~] "WhatsApp'ta Ahmet'e yarın geliyorum yaz": modelsiz gönderir; ad, sohbet başlığı ve boş kutu doğrulanmadan yazmaz, yakın ya da aynı adda sorar. "Not Defteri'ne şunu yaz: …" yalnız yazar
- [~] Hazır işler (Claude'suz): "YouTube'da lofi aç", "Google'da hava durumu ara", "Vikipedi'de Ankara'yı aç", "Bluetooth ayarlarını aç", "indirilenler klasörünü aç", "masaüstüne Ödev diye klasör aç", "12 çarpı 8 kaç", "hesap makinesinde 12 çarpı 8 yap", "ekran çözünürlüğüm kaç"
- [~] `/ogret` … `/ogret bitir <ad>`: gösterilen işi kaydeder, `/ogret yap <ad>` tekrarlar; parolalar tuş kaydından alınmaz, ilk çalıştırmada Windows kimlik penceresinde sorulup Kimlik Bilgileri Yöneticisi'nde saklanır ve yazmadan önce alan/site (`https`) doğrulanır; banka, kart, CVV ve tek kullanımlık kod alanları kullanıcıya bırakılır; öbür yazılar `ogretilenler.json` içinde düz metindir
- [~] `/zamanla her cuma 18:00 <iş>`: iş yalnız Ajan açıkken yapılır; zamanlanmış iş yeni iş kuramaz
- [~] `/duzelt <yönerge>`: seçili yazıyı yeniden yazıp yerine koyar (yalnız sürüş modu)
- [~] `/toplu pdf|ad|tasi|kopyala|resim`: önce planı gösterip sorar, `/geri` ya da `/toplu geri` geri alır
- [~] `/tablo [kirp|"dosya"]`: tabloyu `Belgeler\Ajan Tablolar` altında .xlsx yapar, toplamları denetler (yalnız Claude)
- [~] `/bakim`, `/bakim disk C:`, `/bakim temizle`: yavaşlık ve disk raporu; 7 günden eski geçici dosyaları onayla Geri Dönüşüm Kutusu'na taşır
- [~] `/tarayici` ya da "Ajan tarayıcısını aç": Ajan'ın günlük tarayıcıdan ayrı, kendi profilli penceresi (Chrome, yoksa Edge). Girişi kullanıcı yapar; "Ajan tarayıcısında … yap" deyince okur, tıklar, yazar, her eylem aynı onay kapısından geçer. Parola, kart ve kod alanına yazmaz. İç çerçeveler (iframe), dosya yükleme ve indirme yok; sayfanın soru penceresini yalnız iptal eder. Yalnız Windows
- [~] Dinamik ada (`gorunum: "ada"`, varsayılan): ekranın üst ortasında yalnız işi varken görünen siyah hap; dinlerken dalga ve süre, çalışırken adım ve durdurma, bitince sonuç. Sağ Ctrl yarım saniye tutulunca dinler, iki kez basılınca sürekli dinleme açılır/kapanır (üstte ince mor çizgi), Esc sözü bırakır, Ctrl+Alt+Boşluk sohbeti açar. Çalışırken tıklamalar arkaya geçer (sol Ctrl basılıyken geçmez). Tam ekranda yalnız soru ve çağrılan dinleme görünür. Görünüm ayarlardan seçilir: siyah ada, cam ada (`"cam"`) ya da eski çubuk (`"cubuk"`). Yalnız Windows.
- [~] Ses: kayıt en çok 90 sn; tuş basılıyken sessizlikte kesilmez (en çok 120 sn); yarım cümlede “Devam et, dinliyorum…”; süre, seviye ve yazı konuşurken görünür. Sesli not mikrofonu sürekli dinlemeyle paylaşır
- [~] "Sesimi ayarla" (`/ses-ayari`, `ajan ses-ayari`): 25 kısa cümle okutur, kurulu modelleri ve ses ayarlarını bu kayıtlarla ölçer; ancak belirgin ve tutarlı kazanç varsa değiştirir (`ses_ayari`). Yarıda kalırsa kaldığı yerden sürer. Kayıtlar yalnız bu bilgisayarda; "ses örneklerimi sil" hepsini siler
- [~] Yaparken gösterme: Ajan'ın kendi imleci (arayüzün mavi-mor renklerinde) yumuşak bir yolla hedefe kayar, varınca tıklar, yanında ne yaptığını yazar; adımlar arasında ekranda bekler. Kullanıcının imlecinden ayrıdır, tıklamayı engellemez. Çerçeve yalnız rehber modunda
- [~] İmleç hızı (`imlec_hizi`): Ayarlar'dan yavaş, normal ya da hızlı
- [~] Windows’ta ham mikrofon sesi seçeneği sürücü efektlerini atlamayı dener. Desteklenmiyorsa konuşma kipine döner. Sürekli dinlemede değişiklik yeni oturumda uygulanır.
- [~] Konuşurken hazırlık (`konusurken_ac`, isteğe bağlı): sağ Ctrl ile konuşurken adı geçen WhatsApp, Spotify, Discord ya da Steam, söz bitmeden açılmaya başlar; ekrandaki bir şeyden söz ediliyorsa beklenir
- [~] Canlı Kontrol (“canlı kontrolü aç”, çubuktaki düğme): Ajan sürekli dinler ve ekranın değiştiğini izler; iş sürerken söylenen düzeltme (“hayır, Mehmet'e gönder”) baştan başlamadan işe katılır, her adımın sonucu ekranda denetlenir, etkisiz tekrar ve art arda hata işi durdurur. Kendiliğinden açılmaz; banka, parola ve yönetici pencerelerinin içeriğine bakmaz
- [~] Öğretmen modu (“öğretmen modunu aç”): sıradaki adımı ekranda işaretler ve anlatır, tıklamaz ve yazmaz
- [~] Konuşarak araya girme: iş sürerken “dur” ya da “Ajan, …”
- [~] Yüz (`yuz`, açık gelir): adada ve sohbette iki göz ile ağız; dinlerken, düşünürken, çalışırken, konuşurken, iş bitince ve olmayınca ifadesi değişir, ağzı sesle oynar, gözleri Ajan'ın imlecini (sohbette fareyi) izler
- [~] Cam kenar (`cam_kenar`, açık gelir): Ajan ekrana bakarken ekranın dört kenarında cam çerçeve belirir, `/izle` sürerken kalır; tıklamayı geçirir, Ajan'ın aldığı görüntüye girmez
- [~] Dokununca bekleme: fare ya da klavye kullanılınca Ajan durup elin çekilmesini bekler, ekrana yeniden bakıp sürdürür; Esc bırakır, iki Esc acil durdurur
- [~] Benzer cümle: hatırlanan iş ek, sıra ve dolgu sözler değişse de Claude'suz yinelenir; emin değilse modele gider
- [~] Boşta bellek (`ses_bosta_dk`, varsayılan 10): ses kullanılmayınca konuşma modeli bellekten bırakılır, tuşa basınca arkada yüklenir
- [~] Tekrar freni: etkisiz aynı adım üçüncü kez yapılmaz, aynı mesaj ikinci kez gönderilmez; sonuç ekranda görülmeden “bitti” denmez
- [~] Model seçimi `/ayarlar`'da: hızlı işler `claude_hizli` (Sonnet 5.6), zor işler `claude_guclu` (Opus 5.6)
- [~] Dosya ya da komut çıktısı okunduktan sonra veri taşıyabilen adres açılacaksa sorulur
## Kapsam dışı
macOS/Linux, ChatGPT girişi (abonelik yok), 74 dil, kendini güncelleme, CUDA fare modeli.

## Süre hedefleri (release, p50)
Ekran yakalama+JPEG ≤ 60 ms · öğe listesi ≤ 150 ms · anında komut kararı ≤ 1 ms · tıklama gönderme ≤ 20 ms · durdurma ≤ 30 ms. Model süresi buna dahil değildir.
