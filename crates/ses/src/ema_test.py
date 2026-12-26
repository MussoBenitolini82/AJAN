# ema.py'nin okunus bolumu: yalniz standart kitaplik ister, ses uretmez.
#   python crates/ses/src/ema_test.py [cmudict.dict yolu]
# Sozluk yoksa (AJAN_EMA ya da E:/Ajan/modeller/ema) ona bagli testler atlanir.
import importlib.util, os, re, sys, unittest

sys.dont_write_bytecode = True
BURASI = os.path.dirname(os.path.abspath(__file__))
YOL = os.path.join(BURASI, "ema.py")
SOZLUK = sys.argv.pop(1) if sys.argv[1:] and sys.argv[1].endswith(".dict") else os.path.join(os.environ.get("AJAN_EMA", "E:/Ajan/modeller/ema"), "cmudict.dict")
if len(sys.argv) < 2:
    sys.argv.append(".")
    ek = True
else:
    ek = False
_t = importlib.util.spec_from_file_location("ema", YOL)
ema = importlib.util.module_from_spec(_t)
_t.loader.exec_module(ema)
if ek:
    sys.argv.pop()
S = ema.sozluk(SOZLUK)


def c(m):
    return ema.cevir(m, S)


# Hicbir harfi degismemesi gereken gunluk cumleler.
TURKCE = """
Bugün hava çok güzel, biraz yürüyelim mi?
Akşam yemeğinde ne pişireceksin?
Annem pazardan taze fasulye almış.
Çocuklar bahçede top oynuyor.
Sabah erken kalkıp koşuya çıktım.
Ali ile Can okula birlikte gidiyor.
Deniz bu sabah çok dalgalıydı.
Kahveni sade mi içersin, şekerli mi?
Dün gece hiç uyuyamadım.
Bana bir bardak su verir misin?
Yarın sabah dişçiye gideceğim.
Kedi kanepenin altına saklanmış.
Bu ay elektrik faturası yüksek geldi.
Ekmek almayı unutma.
Toplantı ertelendi, haberin olsun.
Kargom hala gelmedi.
Telefonun şarjı bitmek üzere.
Kapıyı kilitledin mi?
Yağmur yağarsa pikniği iptal ederiz.
Son otobüs kaçta kalkıyor?
Bu film beni çok etkiledi.
Kitabı masanın üstüne bıraktım.
Öğretmenimiz bugün gelmedi.
Hesabı ayrı ayrı ödeyelim.
Tatilde Bodrum'a gitmeyi düşünüyoruz.
Ankara'da kar yağışı bekleniyor.
İstanbul trafiği yine felç oldu.
Babam arabayı servise bıraktı.
Marketten süt, yumurta ve peynir aldım.
Çorbaya biraz daha tuz at.
Şarkının sözlerini ezberledim.
Dersten sonra kütüphanede buluşalım.
Bu soruyu bir türlü çözemedim.
Kardeşim üniversite sınavına hazırlanıyor.
Pencereyi aç, içerisi çok sıcak.
Ocağın altını kıs, taşacak.
Yeni ayakkabılarım ayağımı vuruyor.
Halil amca bize kiraz getirdi.
Emre ile Selin nişanlandı.
Düğün gelecek hafta sonu.
Doktor bol su içmemi söyledi.
İlaçlarını tok karnına al.
Bu akşam maç var, birlikte izleyelim.
Galatasaray son dakikada gol attı.
Fenerbahçe deplasmanda berabere kaldı.
Kaleci penaltıyı kurtardı.
Hakem oyunu durdurdu.
Sahilde uzun bir yürüyüş yaptık.
Komşumuz çok gürültü yapıyor.
Asansör yine bozulmuş.
Kirayı ayın başında ödüyorum.
Bankada sıra çok uzundu.
Fişi saklamayı unutma.
Bu gömlek sana çok yakışmış.
Çamaşırları ipe astım.
Bulaşık makinesi çalışmıyor.
Musluk sabaha kadar damladı.
Tamirci öğleden sonra gelecek.
Duvarı maviye boyadık.
Balkondaki çiçekleri suladım.
Fethiye'de deniz hala sıcak.
Ethem Bey toplantıya katılamayacak.
Mithat amca emekli oldu.
Nuh'un gemisi eski bir hikayedir.
Fethi Bey yeni müdürümüz oldu.
Lütfi abi selam söyledi.
Mahmut usta motoru söktü.
Behçet Bey sizi bekliyor.
Yahya hala uyuyor.
Nihal ablanın kızı doğdu.
Bu tür hatalar herkesin başına gelir.
Dosyayı masaüstüne kaydettim.
Ekranı biraz kısar mısın?
Bilgisayarım çok yavaşladı.
Yazıcının kartuşu bitmiş.
Klavyenin bir tuşu takılıyor.
Fareyi yeniden taktım, düzeldi.
Sesi biraz aç, duyamıyorum.
Müziği duraklattım.
Videoyu tam ekran yaptım.
Aradığın dosyayı indirilenler klasöründe buldum.
Şifreni kimseyle paylaşma.
Mesajı gönderdim, cevap bekliyorum.
Pencereyi kapattım, başka bir şey var mı?
Bu düğme ne işe yarıyor?
Ayarlar sayfasını açtım.
Bağlantı koptu, yeniden deniyorum.
Güncelleme tamamlandı, bilgisayarı yeniden başlat.
Diskte yer kalmamış.
Klasörün adını değiştirdim.
Eski dosyaları çöpe taşıdım.
Alarmı yediye kurdum.
Hatırlatıcıyı akşama ekledim.
Notunu kaydettim.
Bu konuyu yarın konuşalım.
Rapor hazır, göz atabilirsin.
Sınav konuları çok ağır.
Matris çarpımında sıra önemlidir.
İntegralin sınırlarını yanlış yazmışsın.
Türev almayı biliyor musun?
Bu denklemin iki kökü var.
Vektörlerin toplamı sıfır çıkıyor.
Basınç, kuvvetin alana oranıdır.
Isı ile sıcaklık aynı şey değildir.
Moment hesabında kolu unutma.
Milin çapını büyütmek gerekiyor.
Rulmanı sıkı geçme ile taktık.
Parçanın ortasına delik açtım.
Kaynak dikişini kontrol et.
Çelik bakırdan daha serttir.
Dişli oranını yeniden hesapladım.
Cıvatayı fazla sıkma, kırılır.
Devrede kısa devre olmuş.
Pil ters takılmış.
Suyun kaynama noktası basınçla değişir.
Atom çekirdeğinde proton ve nötron bulunur.
Dünya güneşin çevresinde döner.
Ay tutulması bu gece görülecek.
Deprem çantası hazırladın mı?
Orman yangınları kontrol altına alındı.
Göl kurumaya yüz tutmuş.
Kuşlar güneye göç ediyor.
Köpek bütün gece havladı.
Balık tutmaya gidiyoruz.
Atlar çayırda otluyor.
Arılar bu yıl az bal yaptı.
Tavuklar erkenden yumurtladı.
Kuzu annesinin peşinden koştu.
Bahçeye domates ve biber diktik.
Zeytinler erken olgunlaştı.
Karpuz kan kırmızı çıktı.
Mandalina mevsimi geldi.
Üzümleri yıkayıp dolaba koydum.
Mantı açmak sabır ister.
Hamur biraz daha dinlensin.
Pilav dibini tutmuş.
Köfteyi mangalda pişirdik.
Lahmacun ince olmalı.
Çay demlendi, buyurun.
Türk kahvesi köpüklü olur.
Baklavanın şerbeti az olmuş.
Salataya nar ekşisi koy.
Mercimek çorbası içimi ısıttı.
Tarifte üç yumurta yazıyor.
Fırını önceden ısıt.
Sofrayı kurdum, hadi gelin.
Afiyet olsun, eline sağlık.
Misafirler kapıda bekliyor.
Hoş geldiniz, buyurun oturun.
Geçmiş olsun, nasıl oldun?
Başın sağ olsun.
İyi ki doğdun, nice yıllara!
Kolay gelsin, işler nasıl?
Allah kavuştursun.
Yolun açık olsun.
Kendine iyi bak.
Görüşmek üzere, hoşça kal.
Rica ederim, ne demek.
Kusura bakma, geç kaldım.
Teşekkür ederim, çok naziksin.
Özür dilerim, yanlış anladım.
Sana bir sır vereyim mi?
Kimseye söyleme ama taşınıyoruz.
Bu işte bir gariplik var.
Neden bana daha önce söylemedin?
Hangi yoldan gidelim?
Nerede kalmıştık?
Kim bilir ne zaman döner.
Ne kadar sürer dersin?
Kaç kişi geleceğiz?
Nasıl bir şey arıyorsun?
Hiç fikrim yok.
Bence bu renk daha güzel.
Sence hangisini alsam?
Bize de bekleriz.
Ona selamımı ilet.
Beni sonra ara.
Sizi yarın arayacağım.
Bunu kimin yaptığını biliyorum.
Şunu bana uzatır mısın?
O kadar da zor değil.
Her şey yoluna girecek.
Hep aynı hatayı yapıyorsun.
Hem ucuz hem sağlam.
Ya sen gel ya ben geleyim.
Ne yağmur ne kar yağdı.
Hatta bir kez daha denedik.
Yani sonuç değişmedi.
Belki yarın daha iyi olur.
Sanki dün gibi hatırlıyorum.
Tam da bunu söyleyecektim.
Az kalsın düşüyordum.
Ancak üç gün dayanabildi.
Kan testi sonuçları çıktı.
Diz ağrım geçmedi.
Göz doktorundan randevu aldım.
Kalp atışların normal.
Tansiyonum biraz düşük.
Ateşi düşünce uyudu.
Bol bol dinlen, terle.
Spor yapmadan önce ısın.
Yoga dersine yazıldım.
Tenis kortu dolu.
Basket maçı kaçta başlıyor?
Milli takım yarı finale çıktı.
Antrenör oyuncu değiştirdi.
Lig bu hafta sona eriyor.
Rakip takım çok sert oynadı.
Madalya töreni duygusaldı.
Tiyatroya iki bilet aldım.
Konser açık havada olacak.
Ressamın son sergisini gezdik.
Roman okumayı seviyorum.
Şiir kitabını bitirdim.
Yazar imza günü düzenliyor.
Müzede fotoğraf çekmek yasak.
Kale surları onarılıyor.
Cami avlusu çok kalabalıktı.
Osmanlı döneminden kalma bir çeşme.
Cumhuriyet bayramını kutladık.
Atatürk'ün Nutuk'unu okudum.
Meclis yeni yasayı görüşüyor.
Seçim sonuçları açıklandı.
Belediye yolları asfaltladı.
Vergi borcunu yapılandırdım.
Dolar yine yükseldi.
Altın fiyatları düştü.
Emekli maaşları yatmış.
Kredi başvurum onaylandı.
Dükkanın kirası çok pahalı.
Esnaf bu yıl zorlanıyor.
Müşteri memnun kaldı.
İş görüşmem iyi geçti.
Patron zam yapacağını söyledi.
Mesai altıda bitiyor.
Yıllık iznimi kullanacağım.
Sözleşmeyi imzaladık.
Şirket yeni binaya taşındı.
Müdür seni soruyor.
Sunumu bitirdim.
Projeyi zamanında teslim ettik.
Ödevimi son gün yaptım.
Notlarım yükseldi.
Yurtta yer kalmamış.
Kantin bugün kapalı.
Hoca yoklama aldı.
Kalemim yazmıyor, seninki var mı?
Sayfa kırk ikiyi açın.
Tahtayı siler misin?
Zil çaldı, sınıfa girelim.
Servis erken geldi.
Tramvay durağı köprünün altında.
Metro seferleri gece de sürüyor.
Vapur iskeleden ayrıldı.
Uçağımız rötar yaptı.
Bavulum kayboldu.
Pasaportumun süresi dolmuş.
Otelde boş oda yok.
Taksi çağırır mısın?
Yolda lastik patladı.
Benzin almamız lazım.
Trafik lambası bozuk.
Sağdan ikinci sokağa dön.
Köprü ücreti artmış.
Harita bizi yanlış yere götürdü.
Kamp ateşi yaktık.
Dağda sis vardı.
Kar tatili ilan edildi.
Rüzgar çatıyı uçurdu.
Fırtına yaklaşıyor.
Hava yarın açacak.
Nem oranı yüksek.
Gökkuşağı çıktı, bak!
Yıldızlar bu gece çok parlak.
Halıyı silkeledim.
Perdeleri yıkadık.
Lamba yanmıyor, ampulü değiştir.
Koltuğun yayı kırılmış.
Dolapta kışlıklar var.
Terlikler kapının yanında.
Çatal bıçak eksik.
Sabun bitmiş, yenisini al.
Havlular temiz.
Saçımı kestirdim.
Berber bugün kapalı.
Kazağım küçüldü.
Düğmesi kopmuş, dikeyim.
Bu kumaş ipek değil, saten.
Mor çanta kimin?
Pembe elbise çok hoş.
Siyah beyaz bir fotoğraf buldum.
Bebeğin ilk dişi çıktı.
Dedem eski günleri anlattı.
Teyzem Almanya'dan döndü.
Dayım balıkçı teknesi aldı.
Kuzenim askere gidiyor.
Torunlar bayramda gelecek.
Ailece yemeğe çıktık.
Ege Üniversitesi'nde okuyor.
Kerem ve Aslı Konya'da oturuyor.
Barış Manço'nun şarkılarını severim.
Sezen Aksu yeni albüm çıkardı.
Kemal Sunal filmleri hiç eskimiyor.
Orhan Pamuk yeni bir roman yazmış.
Yaşar Kemal Adana'lıydı.
Hakan Çalhanoğlu golü attı.
Arda Güler oyuna girdi.
Mert, Okan ve Tolga halı sahada.
Baran Ankara'ya taşındı.
İbrahim Erzurum'dan arıyor.
Mustafa ile Osman ortak oldu.
Seda ile Eda ikiz.
Lara ve Mira parkta.
Koray gitar çalıyor.
Trabzon'da hamsi bol.
Rize'de çay hasadı başladı.
Edirne'nin ciğeri meşhurdur.
Batman'da petrol çıkıyor.
İran sınırında yoğunluk var.
Paris ve Roma gezisi planlıyoruz.
Berlin'de hava soğukmuş.
Japonya'da kirazlar açmış.
Bana bak, sen haklısın.
Sen de gel, on kişi olduk.
Can sıkıntısından patladım.
Ben bir şey demedim.
Bin atlı akınlarda çocuklar gibi şendik.
Dost kara günde belli olur.
Damlaya damlaya göl olur.
Ak akçe kara gün içindir.
Sakla samanı, gelir zamanı.
Bal tutan parmağını yalar.
Ne ekersen onu biçersin.
Tatlı dil yılanı deliğinden çıkarır.
Balon patladı, bebek ağladı.
Holding yeni bir otel kuruyor.
Doping testi temiz çıktı.
Parti lideri miting yaptı.
Hamburger ve kola söyledim.
İdeal kilona ulaşmışsın.
Reel gelir azaldı.
Teorem ispatlandı.
Fitness salonuna yazıldım.
Ideal bir cozum bulduk.
Bugun hava nasil?
Yarin sabah toplanti var mi?
Bana bir kahve yap.
Lale Devri.
Aday memur.
Son dakika haberi.
Ana sayfa.
Mavi tur.
Van kedisi.
Dede Efendi.
Ada vapuru.
Kara tren gecikir belki hiç gelmez.
""".strip().split("\n")

# Ingilizce sozlukte de bulunan ya da kalibi benzeyen Turkce ad ve sozcukler.
ADLAR = """Ali Can Deniz Ada Eda Seda Lara Mina Mira Tuba Arda Baran Kemal Hasan Osman Emir Koray Leyla Yahya Ethem Fethi Mithat Mahmut Behçet Nihal
Ankara Bursa Rize Van Batman Mardin Fethiye Ege Marmara Roma Paris Berlin Madrid Dubai Hong Barcelona İran Portugal
Kaya Aydın Tamer Turgut Aslan Kaplan Kurt Demirel Pamuk Aksu Rana Selin Sema Sena Suna Nur Nil Aylin Bora Berk Kaan
Son Yeni Bir Bu Her Hep Can Al Ver Sen Ben Biz On Bin Kan Dal Masa Kale Lale Kalan Not Yan Ana Ara Alt Orta Tepe Balon Patron Moment Kamp
Parti Pizza Radyo Metro Otel Bomba Limon Mango Salon Tank Test Tablet Telefon Internet Radar Robot Motor Model Plan Profil Program Format""".split()

OKUNUS = {
    "YouTube'dan": "yutub'dan",
    "Chrome'da": "krom'da",
    "WhatsApp'tan": "vatsap'tan",
    "iPhone'umu": "ayfon'umu",
    "FaceTime'dan": "feystaym'dan",
    "AirPods": "eyrpods",
    "Blinding Lights çalıyor.": "blaynding layts çalıyor.",
    "Shape of You şarkısını açtım.": "şeyp ov yu şarkısını açtım.",
    "Save Your Tears açıldı.": "seyv yor tiyırs açıldı.",
    "Google Drive'da": "gugıl drayv'da",
    "Ed Sheeran - Shape of You ve Thinking Out Loud var.": "ed şirın - şeyp ov yu ve tinking aut laud var.",
    "What is your name?": "vat iz yor neym?",
    "I love this song.": "ay lav dis song.",
    "Time is money.": "taym iz mani.",
    "Her can değerli.": "Her can değerli.",
    "YouTube'da What Do You Mean açtım.": "yutub'da vat du yu min açtım.",
    "Hong Kong ve Las Vegas uzak.": "Hong Kong ve Las Vegas uzak.",
    "rapor.pdf'i açtım.": "rapor nokta pe de fe'i açtım.",
    "main.rs": "meyn nokta re se",
    "README.md": "ridmi nokta em di",
    "setup.exe": "setap nokta egze",
    "şarkı.mp3": "şarkı nokta em pe üç",
    "ali.veli@gmail.com": "ali nokta veli et cimeyl nokta kom",
    "www.trendyol.com": "trendyol nokta kom",
    "https://github.com/ali/repo adresi": "githab nokta kom adresi",
    "SQL": "es kü el",
    "JSON": "ceysın",
    "RTX 4060": "re te iks 4060",
    "GPT-5": "ge pe te 5",
    "THY": "te he ye",
    "SSD": "es es di",
    "USB": "u se be",
    "PDF": "pe de fe",
    "TL": "TL",
    "250 TL'lik": "250 TL'lik",
    "KIRMIZI ISPARTA": "KIRMIZI ISPARTA",
    "ODTÜ": "ODTÜ",
    "144 Hz": "144 hertz",
    "500 MB": "500 megabayt",
    "3.2 GHz": "3.2 gigahertz",
    "90 km/s": "saatte 90 kilometre",
    "12 MB/s": "saniyede 12 megabayt",
    "1080p": "1080 pe",
    "4K": "4 ke",
    "1920x1080": "1920 çarpı 1080",
    "100x60x10 plaka": "100 çarpı 60 çarpı 10 plaka",
    "10-15 dakika": "10 ila 15 dakika",
    "Skor 3-1.": "Skor 3 1.",
    "2024-2025 sezonu": "2024 2025 sezonu",
    "0532-123-4567": "0532-123-4567",
    "-5 derece": "-5 derece",
    "25°C": "25 derece",
    "1,5 milyon $": "1,5 milyon dolar",
    "%18": "%18",
    "15.30'da": "15.30'da",
    "$49.99": "$49.99",
    "12/05/2026": "12.05.2026",
    "v2.0.1": "sürüm 2.0.1",
    "sürüm v2.0.1": "sürüm 2.0.1",
    "v1.2 sürümü": "1.2 sürümü",
    "II. Dünya Savaşı": "ikinci Dünya Savaşı",
    "XX. yüzyıl": "yirminci yüzyıl",
    "XIV. Louis": "on dördüncü luis",
    "Ctrl+Alt+Del": "kontrol+alt+Del",
    "ve/veya": "ve veya",
    "1/2": "1/2",
    "X'te": "iks'te",
    "Wi-Fi": "vayfay",
    "C# ve C++": "si şarp ve si artı artı",
    "vs. gibi": "vesaire gibi",
}

# Uygulama, marka, sarki ve film adlari: hepsi degismeli, sonucta q/w/x kalmamali.
MARKA = """YouTube Chrome Google WhatsApp SolidWorks Spotify Windows Claude Discord Gmail Facebook Twitter Netflix Excel Word PowerPoint Microsoft
iPhone iPad Bluetooth GitHub GitLab ChatGPT OpenAI Gemini Steam Outlook Photoshop Skype Zoom Slack Teams Notion Obsidian Canva Edge Firefox Brave
OneDrive Dropbox Twitch Reddit LinkedIn Pinterest Snapchat Threads Messenger FaceTime AirPods MacBook PyCharm IntelliJ Notepad Docker Kubernetes
Python Java JavaScript TypeScript Node Linux PowerShell Raspberry AutoCAD Lightroom Illustrator CapCut WinRAR NVIDIA GeForce Huawei Xiaomi
PlayStation Xbox Minecraft Fortnite Roblox Cyberpunk Beyonce Adele Shakira Coldplay Metallica Radiohead Interstellar Inception Titanic Joker
Gladiator Sherlock Friends Superman eBay PayPal Bitcoin Starbucks Nike Volkswagen Renault Peugeot Porsche Booking Airbnb Uber Shopify WordPress
Ollama DeepSeek Copilot Midjourney Whisper Anthropic Liverpool Chelsea Browser Laptop Thunder Yellow Perfect Hello Flowers""".split()
AD_DIZI = """Google Maps|Google Translate|Google Meet|Google Photos|Apple Music|Apple Watch|Disney Plus|Visual Studio Code|After Effects|Nintendo Switch
Counter Strike|League of Legends|Call of Duty|Red Dead Redemption|The Witcher|Assassin's Creed|Rocket League|God of War|Taylor Swift|Billie Eilish
Ed Sheeran|Justin Bieber|Lady Gaga|Imagine Dragons|The Beatles|Pink Floyd|Michael Jackson|Daft Punk|Travis Scott|Blinding Lights|Bohemian Rhapsody
Someone Like You|Rolling in the Deep|Bad Guy|Stairway to Heaven|Smells Like Teen Spirit|The Godfather|The Dark Knight|Fight Club|Pulp Fiction
The Matrix|Harry Potter|Lord of the Rings|Breaking Bad|Game of Thrones|Stranger Things|Black Mirror|House of Cards|Iron Man|The Avengers
Fast and Furious|Burger King|Hugging Face|Champions League|Premier League|Hotel California""".replace("\n", "|").split("|")
INGILIZCE = """How are you today?|Where is the nearest station?|Can you help me with this?|The weather is nice today.|Thank you very much.
See you tomorrow morning.|Please open the door.|I would like a cup of coffee.|She sells sea shells by the sea shore.|We are going to the beach.
Do you speak English?|My name is John.|This is a beautiful day.|Let's go to the park.|He was working all night.|I don't understand the question.
Could you repeat that, please?|The quick brown fox jumps over the lazy dog.|To be or not to be, that is the question.|Practice makes perfect.
Better late than never.|Knowledge is power.|Actions speak louder than words.|The early bird catches the worm.|May the force be with you.
I'll be back.|Houston, we have a problem.|Think different.|Happy birthday to you.|Merry Christmas and a happy new year.
Good morning, how can I help you?|Your order has been shipped.|Access denied.|Please check your internet connection.|Press any key to continue.
I will call you later.|How do you do?|What do you mean?|We are the champions.|It is raining outside.""".replace("\n", "|").split("|")


class Komut(unittest.TestCase):

    def test_unlusuz_sozcuk(self):
        # "msgr": yazilisinda unlu yok, okunusunda AA var.
        self.assertEqual(ema.sesle("msgr", "M AA0 N S IY1 N Y ER0".split())[0], "m")

    def test_sozluk_yoksa_cokmez(self):
        self.assertEqual(ema.sozluk("yok.dict"), {})
        self.assertEqual(ema.cevir("Merhaba, YouTube açık.", {}), "Merhaba, yutub açık.")
        self.assertEqual(ema.cevir("", {}), "")


@unittest.skipUnless(S, "cmudict.dict yok")
class Okunus(unittest.TestCase):
    def test_turkce_cumleler_degismez(self):
        self.assertGreaterEqual(len(set(TURKCE)), 300)
        for m in TURKCE:
            with self.subTest(m):
                self.assertEqual(c(m), m)
        m = " ".join(TURKCE)
        self.assertEqual(c(m), m)

    def test_turkce_ingilizce_adin_yaninda_degismez(self):
        for w in ADLAR:
            for m in (w, f"YouTube {w} açık", f"{w} YouTube açık", f"Google {w}", f"Chrome ve {w}, Netflix'te {w}."):
                with self.subTest(m):
                    self.assertIn(w, re.findall(r"[^\W\d_]+", c(m)))
        for m in TURKCE:
            if m[-1] == ".":
                self.assertEqual(c(m[:-1] + " ve YouTube açık."), m[:-1] + " ve yutub açık.")

    def test_beklenen_okunuslar(self):
        for m, y in OKUNUS.items():
            with self.subTest(m):
                self.assertEqual(c(m), y)

    def test_adlar_cevrilir(self):
        for m in MARKA + AD_DIZI:
            with self.subTest(m):
                y = c(m + " açıldı.")
                self.assertNotRegex(y, "[qwxQWX]")
                self.assertTrue(y.endswith(" açıldı."), y)
                for w in m.split():
                    if w not in ("in", "and"):
                        self.assertNotIn(w, y.split())
                # Turkce ek oldugu gibi kalir.
                self.assertTrue(c(m + "'da ara").endswith("'da ara"))

    def test_ingilizce_cumleler(self):
        for m in INGILIZCE:
            with self.subTest(m):
                y = c(m)
                self.assertNotRegex(y, "[qwxQWX]|th|sh|ck")
                self.assertGreater(sum(a != b for a, b in zip(m.split(), y.split())), len(m.split()) // 2)
                # Turkce cumlede tirnak icinde de Ingilizce okunur, Turkcesi kalir.
                t = c(f'Ona "{m}" yazdım, bir de sen bak.')
                self.assertTrue(t.startswith('Ona "') and t.endswith('" yazdım, bir de sen bak.'), t)


if __name__ == "__main__":
    unittest.main()
