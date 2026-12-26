# Ajan'in EMA Lightning ses sureci (bkz. ema.rs). Aga cikmaz, okudugu metni diske yazmaz.
# Giris: satir basina "<no> <metin>" (UTF-8); yeni satir suren uretimi keser, bos metin yalniz keser.
# Cikis: yuklenince "EMA2", sonra geldikce <no><bayt><ses> (u32, u32, 48 kHz s16 tek kanal).
# Her satirin sonunda uzunlugu 0 olan bir parca gelir; ses uretilemediyse HATA.
import os, re, struct, sys

KOK = sys.argv[1]
HATA = 0xFFFFFFFF

# --- Ingilizce sozcukler Turkce okunusuyla yazilir: model yalniz Turkce bilir. ---
def tablo(m):
    return {k: v.replace("_", " ") for k, v in (x.split("=") for x in m.split())}


SES = tablo(
    "AA=a AE=e AH=a AO=o AW=au AY=ay EH=e ER=ır EY=ey IH=i IY=i OW=o OY=oy UH=u UW=u B=b CH=ç D=d DH=d F=f G=g HH=h "
    "JH=c K=k L=l M=m N=n NG=ng P=p R=r S=s SH=ş T=t TH=t V=v W=v Y=y Z=z ZH=j"
)
UNLU = frozenset("AA AE AH AO AW AY EH ER EY IH IY OW OY UH UW".split())
# Gunluk dilde yerlesmis okunuslar ve sozlukte olmayan adlar.
OZEL = tablo(
    "youtube=yutub chrome=krom google=gugıl whatsapp=vatsap solidworks=solidvörks spotify=spotifay windows=vindovs claude=klod "
    "discord=diskord gmail=cimeyl facebook=feysbuk twitter=tivitır netflix=netfliks excel=eksel word=vörd powerpoint=pavırpoynt "
    "microsoft=maykrosoft iphone=ayfon ipad=ayped ipados=ayped_o_es ios=ay_o_es macos=mek_o_es wifi=vayfay bluetooth=blutut "
    "github=githab gitlab=gitleb chatgpt=çet_ci_pi_ti openai=opın_ey_ay gemini=cemini steam=stim outlook=autluk photoshop=fotoşop "
    "online=onlayn offline=oflayn the=dı download=davnlod update=apdeyt play=pley display=displey image=imıc message=mesıc page=peyc "
    "edge=ec weeknd=vikınd live=layv store=stor home=hom drive=drayv office=ofis taylor=teylır show=şov shop=şop shopping=şoping "
    "nvidia=envidya geforce=ciforsa radeon=radeon asus=asus lenovo=lenovo huawei=huavey xiaomi=şaomi samsung=samsung "
    "linkedin=linkdin reddit=redit twitch=tviç snapchat=snepçet pinterest=pintırıst telegram=telegram tiktok=tiktok zoom=zum "
    "trello=trello figma=figma canva=kanva notion=noşın obsidian=obsidyın docker=dokır kubernetes=kubernetis python=paytın "
    "java=cava javascript=cavaskript typescript=taypskript linux=linuks ubuntu=ubuntu android=android wikipedia=vikipedi "
    "firefox=fayırfoks opera=opera brave=breyv safari=safari disney=dizni youtuber=yutubır vlog=vlog podcast=podkest "
    "minecraft=maynkraft fortnite=fortnayt valorant=valorant roblox=robloks playstation=pleysteyşın xbox=eksboks nintendo=nintendo "
    "autocad=otoked arduino=arduino raspberry=razberi ollama=olama anthropic=entropik copilot=kopaylıt deepseek=dipsik "
    "beyonce=biyonse adele=edel rihanna=rihanna coldplay=koldpley eminem=eminem metallica=metalika shakira=şakira dua=dua lipa=lipa "
    "billie=bili eilish=ayliş bieber=bibır sheeran=şirın sia=sia drake=dreyk queen=kuin beatles=bitıls nirvana=nirvana "
    "marvel=marvıl avengers=evencırs batman=betmen spiderman=spaydırmen hogwarts=hogvorts potter=potır stranger=streyncır "
    "interstellar=intırstelır inception=insepşın oppenheimer=openhaymır barbie=barbi titanic=titanik joker=cokır imdb=ay_em_di_bi "
    "bitcoin=bitkoyn ethereum=eteryum amazon=amazon paypal=peypal ebay=ibey starbucks=starbaks nike=nayk adidas=adidas "
    "renault=reno peugeot=pejo citroen=sitroen volkswagen=folksvagen chevrolet=şevrole hyundai=hyunday porsche=porşe "
    "mercedes=mersedes tesla=tesla airbnb=eyrbienbi uber=uber booking=buking zara=zara wordpress=vördpres shopify=şopifay "
    "bowling=bovling jogging=coging laptop=leptop desktop=desktop iron=ayrın instagram=instagram superman=supırmen tears=tiyırs just=cast hello=helo today=tudey tomorrow=tumorov together=tugedır "
    "california=kaliforniya avatar=avatar notepad=notped messenger=mesıncır midjourney=midcörni ryzen=rayzın thrones=trons peaky=piki "
    "mcdonald=mekdonald cyberpunk=saybırpank starboy=starboy pycharm=payçarm intellij=inteliç winrar=vinrar radiohead=reydiyohed node=nod "
    "levitating=leviteyting guetta=geta linkin=linkin ctrl=kontrol esc=eskeyp enter=entır backspace=bekspeys "
    "nvme=en_vi_em_i async=eysink localhost=lokalhost readme=ridmi login=login logout=logaut plugin=plagin widget=vicıt "
    "blog=blog blogger=blogır influencer=influensır spam=spem emoji=emoji selfie=selfi smartphone=smartfon hotspot=hotspot "
    "router=rutır browser=bravzır firewall=fayırvol malware=melver ransomware=rensımver tshirt=tişört blockchain=blokçeyn "
    "anime=anime manga=manga hashtag=heştek startup=startap freelance=frilens freelancer=frilensır champions=çempiyıns "
    "league=lig premier=premiyır league=lig arsenal=arsenal chelsea=çelsi liverpool=livırpul manchester=mençestır "
    "despacito=despasito macbook=mekbuk airpods=eyrpods imessage=ay_mesıc icloud=ay_klaud onedrive=van_drayv vscode=vi_es_kod "
    "huggingface=haging_feys lightroom=laytrum premiere=premiyer illustrator=ilüstratör capcut=kepkat soundcloud=saundklaud "
    "deezer=dizır shazam=şazam crunchyroll=krançirol skype=skayp slack=slek teams=tims vimeo=vimeo ok=okey mb=megabayt"
)
del OZEL["ok"], OZEL["mb"], OZEL["dua"]
# Yalniz Ingilizce soz icinde boyle okunur.
BAGLI = tablo("a=ı to=tu i=ay you=yu of=ov and=end world=vörld work=vörk file=fayl on=on we=vi me=mi")
# Turkcede bulunmayan yazimlar.
YABANCI = re.compile(r"[qwx]|th|sh|ch|ck|ph|gh|oo|ee|ea|ou|ow|tion|ing$|[^aeiou]y$|(ss|ff|pp|gg|bb|dd)$")
# Kalibi Turkceye uyan ama Turkce olmayan yaygin sozcukler.
ING = frozenset(
    """let love time life girl night fire dance iron magic apple music house blue black dark game star queen king moon sun rain
    heart dream baby one never ever forever here there save tears code line name home state table title single simple type
    size user server client default remote local global settings profile project product release version support license
    machine learning engine script build commit merge branch pull issue debug test driver device mobile smart cloud data
    file folder space empty screen mode save open close start stop undo delete insert copy paste rename create move resume
    license premium ultra prime video stories status like comment subscribe follow list playlist remix radio live stage
    hotel california bohemian rhapsody blinding perfect someone hello happy little big bad good best better better land
    island ocean river stone rolling guns roses pink floyd red velvet green golden silver bullet dragon rings hunger games
    fast furious joker godfather prison pirates caribbean dune gladiator avatar frozen lion jungle toy story sherlock
    friends office crown breaking money heist vikings lost house guy boys girls band sound silence ride drive wire
    call duty strike global offensive legends mine craft battle royale creative resolve reader writer maker designer
    update upgrade install setup main include class private static public return import export module package library
    developer manager editor preview document template sample example center control command prompt terminal store
    timeline highlight fashion lifestyle challenge trend review feature details message image picture camera
    """.split()
)
# Turkcede (ad olarak ya da ayni yazimla) de bulunan sozcukler: ancak Ingilizce cumlede degisir.
TURKCE = frozenset(
    """aba abu ac ada adam aday agri aires ajax akin al alan alana alarm album allah alma alper alt ama aman amca amerika amore
    amsterdam ana andorra angola anne apart ara araya arda arena argo argon ari artist as asa asker aslan aspirin at ata
    ataturk ates athena atlas atom aviv ay aybar aydin azar aziz bab baba baca bach bade baht bak bal bale balik balon banda
    bangkok bar barbados barcelona baris basin basket bat batik batman baton bay beirut bel bela belge bella belli ben bence
    beni berber berk berlin bern berna bes beste bey biber bil bilbao bile bin bina bir bit biter bitler biz blok bogota bol
    bologna bomba bonn bonus bora bordeaux borek borges bos bot boy boyar brahms bravo bu buenos bulent bunda burkina buse
    butan cabo cafe cal cam camus can cannes cap cappuccino casa casablanca catania cay cep chopin ciao cini cool cop corum
    costa da dag dakar dal dali dama dan dar dayan de debi dede deger delhi demirel demo den deniz denk dille din dini dip
    diplomat dis disk divan dna do dogan doha doktor dolan don doner dora dort dost dram dubai duman dun duran durum e
    ecevit eda eden eder edin ege ek eke el ela elektron eline elite elle eller elma en engel erbakan eren es esler espresso
    et euro ev evren ezer fanta fare faso fason federal fil file film filo final finale firma fis fitness flamenco florida
    folk forma formal format forum frankfurt frigo gabon gama gambia garson gaz gel gen general genis genoa gent geri germe
    git gol gonder gore goya gram granada grenoble gruba gul gun haber hadd hafif hafta haiti hal hale halen ham hamal
    hamburg hamburger han hane hangar hanoi hap harman has hasta hat hata hay helsinki hem hep her hey hile hiss holding
    honduras hong hot hoy icon idea ideal idealist ikon il ila ilan ile ilk imam iman in inan inanan ince integral inter
    internet is ise islam isle isler it jest jet kabul kadar kader kafka kal kalan kale kalin kalk kalma kalp kama kamp kan
    kanka kaplan kara karaoke karate karma kart kas kase kasik kasten kat katmandu kay kaya kayak kazan kenan kenya ki kilo
    kilogram kim kime kimler kin kip kir kira kirk kivi klan klima koala kocak kok kol koman kong kopek koray korner kosovo
    kraker kral kriz krom kron kuala kuba kukla kula kulis kulp kumar kume kurt kus kyoto la lagos lahey lakin lale lanka
    laos lar lara las latin latte lay lazer legal leman lens leonardo leone leyla libya lille lima liman limbo limit limon
    lineer lira lise liszt ljubljana loca logo lotus lumpur lyon mabel mac macarena maden madrid magma mahal makara makro
    mal mali malin malt malta mama mana manco manet mango manila mantar maradona marina marino marka market marketi marquez
    mart marti masa masaya mask maske mat maya mega meme menu mertens metal mete metre metro mi mil milano milli mina minder
    mine mineral minsk mira miro miting mobil mocha mod model modem modern mola moldova moment monaco monet monitor mono
    mont mor moral morfin mostar motel motif motor motto mozart mu mum muska mutant muzik nadir nairobi nam nane nano napoli
    nara naz ne neon nepal neruda net nice nil nine nisan nominal normal not nota nun nur o oda of ofis ogle ok okey okuma
    okun olay omega omer on ona once opera optik ora orada oral oran orbit organ orman orta osaka oslo ot oval oya oz ozal
    palermo pan panama panda panel panik panter panzer papa para paris park parka parke parma parti partner party pas pasta
    pastel pat patent patron pay pedal peki pekin pele pelerin pena pepe perma peron peru petersburg petrol picasso pike pil
    pilates pille pilot pisa piston pizza plan plankton plaza poker polen polis pompa portal porto portugal poster pot pres
    prim problem profil program protein proton puccini puma quito radar raf rahman ramos rana ray real realist realite redd
    reel reis renk rest rica riga rimel rio riske riyad rna robot rodin rol roma roman ronaldo rossini rota rotterdam ruh
    saat sabah sac sade safari safran sag saha sahil sahip sahne sak sakal salam salata salon salsa salvador sam samba sami
    samoa samos san sana sandal sanki santiago sap sar saran sari sarp sartre sat satan satin savas sayfa sec seda sel selim
    selin sema sen sena sera sergi sert serum servis ses set seti sevilla side sierra sil siler sima sinus sir siren sirk
    sis site size slogan sofa sok sol sola soldan solo son sonar sor sos soy spiker spiral split sprint sri stil stockholm
    su sudan sultan suna suni surat tabak tabaka tablet tadic tam tamer tampon tan tane tango tani tank tanker tara tat
    tatar tay tedesco tek tel telefon telekom teller temel tempo ten tenor tensor teorem tepe ter test tez tibet tiner tip
    titan togo tokyo tolstoy ton tonton top topaz torino tornado total toy transfer transit trend trio troll tuba tuna tur
    turban turbo turk turkmen tut tuzla ulus um un una us uy valencia van vana var vay ve vegas venezuela ver verde verdi
    verona vida video vietnam villa villarreal vilnius viral virus vitamin viva vivaldi vodafone volt ya yahya yak yalan
    yalin yan yanda yani yap yasa yasin yay ye yemen yen yeni yer yoga yogurt yok yol yola yurek yurt yusuf zagreb zaman zan
    zebra zemin zil""".split()
)
# Ingilizce cumlede de oldugu gibi okunan adlar.
AD = frozenset(
    "ali ankara baran burak canan emir erzurum hakan hasan ibrahim iran istanbul izmir ismail kemal marmara mehmet muhammed mustafa osman turgut".split()
)
TURKCE |= AD
# Bunlardan ikisi gecen soz Ingilizcedir ("a" ile "on" sayilmaz).
ISLEV = frozenset(
    "the to you i is are was were what would like your my we they this that of and for with have has do does did will how where when why who it he she him her its our their me be but not can".split()
)
# Ingilizce iki sozcugu baglayabilenler.
BAG = ISLEV | frozenset("a an in on at by no all up out so if or from it".split())
# Turkcesi olmayanlar: "Her can", "Can not" Ingilizce sayilmaz.
ACIK_ISLEV = ISLEV - TURKCE - frozenset("i is are has he me be to as".split())

# Ingilizcede sozcuk olmayan baglaclar: diziyi boler.
AYIRAN = frozenset("ve veya ile var yok bir bu da de mi ama ya en ne al ac bul cal".split())

# Harf harf okunanlar; burada olmayan unsuz dizileri Turkce harf adlariyla okunur.
HARF = tablo(
    "b=be c=ce d=de f=fe g=ge h=he j=je k=ke l=le m=me n=ne p=pe q=kü r=re s=se t=te v=ve w=ve x=iks y=ye z=ze a=a e=e i=i o=o u=u"
)
KISA = tablo(
    "USB=u_se_be SQL=es_kü_el JSON=ceysın JPG=jipeg JPEG=jipeg GIF=gif PC=pi_si CD=si_di DVD=di_vi_di SMS=es_em_es GPS=ci_pi_es SSD=es_es_di "
    "UI=yu_ay UX=yu_iks AI=ey_ay IP=ay_pi VS=vi_es ID=ay_di IT=ay_ti QR=kü_ar PIN=pin SIM=sim IBAN=iban BIOS=biyos IDE=i_de_e "
    "EXE=egze PY=pay JS=ce_es TS=ti_es MD=em_di DOC=dok DOCX=dok_iks WAV=vav OK=okey FPS=ef_pi_es MP=em_pe WIFI=vayfay CLI=si_el_ay "
    "DJ=dicey RGB=ar_ci_bi HBO=eyç_bi_o LG=el_ci HP=eyç_pi BMW=be_em_ve VIP=vi_ay_pi NBA=en_bi_ey UEFI=u_e_fe_i API=a_pe_i KDV=ka_de_ve"
)
# Normallestirici bunlari acar ("turk lirasi").
BIRAK = frozenset("TL KG KM CM MM ML SN DK VB".split())
UZANTI = (
    "pdf txt docx? xlsx? pptx? csv json xml html? css js ts py rs exe dll zip rar png jpe?g gif svg mp[34] wav mkv avi stl step dxf md log ini "
    "bat ps1 sh apk msi iso psd toml ya?ml sldprt sldasm"
).replace(" ", "|")
BIRIM = tablo(
    "ghz=gigahertz mhz=megahertz khz=kilohertz hz=hertz kb=kilobayt mb=megabayt gb=gigabayt tb=terabayt mbps=megabit kbps=kilobit "
    "gbps=gigabit w=vat kw=kilovat kwh=kilovatsaat mah=miliampersaat fps=ef_pi_es p=pe k=ke g=ge x=kat km=kilometre m=metre"
)
SAYI = r"(\d+(?:[.,]\d+)*) ?"
BIRLER = "birinci ikinci üçüncü dördüncü beşinci altıncı yedinci sekizinci dokuzuncu".split()
SOZ = re.compile(r"[^\W\d_]+(?:'[^\W\d_]+)?")
PARCA = re.compile(r"[A-Z]?[a-z]+|[A-Z]+(?![a-z])")


def sozluk(yol):
    s = {}
    try:
        with open(yol, encoding="utf-8") as f:
            for l in f:
                w, *p = l.split("#")[0].split() or [""]
                if p and "(" not in w:
                    s[w] = p
    except OSError:
        pass
    return s


def sesle(k, p):
    """Sozlukteki sesler -> Turkce yazim."""
    p = [(x.rstrip("012"), x[-1] == "0") for x in p]
    harf = re.findall("[aeiouy]+", k)
    r, unlu = "", 0
    for i, (x, hafif) in enumerate(p):
        once, sonra = p[i - 1][0] if i else "", p[i + 1][0] if i + 1 < len(p) else ""
        h = SES.get(x, "")
        if x == "AH" and hafif and i and sonra:
            h = "ı"
        elif x == "ER" and not hafif:
            h = "ör"
        elif x == "AA" and sonra != "R" and (once == "W" or "o" in "".join(harf[min(unlu, len(harf) - 1) :][:1])):
            h = "o"
        elif x == "NG" and sonra in ("K", "G"):
            h = "n"
        elif x == "W" and once == "K":
            h = "u"
        elif x == "AW" and sonra in UNLU:
            h = "av"
        elif x == "Z" and not sonra and len(k) > 3 and k[-1] == "s":
            h = "s"
        unlu += x in UNLU
        if x in ("OW", "UW") and sonra in ("AH", "ER"):
            h += "v"
        elif x == "IY" and sonra in UNLU and sonra[0] != "I":
            h += "y"
        r += h
    return r


def harfle(w):
    return " ".join(HARF.get(c, c) for c in w.lower())


def kisalt(w):
    """Kisaltmanin okunusu; sozcuk gibi okunuyorsa None."""
    b = w.upper()
    if b in BIRAK:
        return None
    if b in KISA:
        return KISA[b]
    if len(w) < 6 and (not re.search("[AEIOU]", b) or re.search("[QWX]", b)):
        return harfle(w)
    return None


def guclu(k, s):
    """Tek basina da Ingilizce oldugu belli."""
    if k in TURKCE:
        return False
    return k in OZEL or k in s and (k in ING or len(k) > 2 and bool(YABANCI.search(k) and re.search("[aeiouy]", k)))


def bitisik(w, s):
    """"FaceTime", "AirPods": parcalarinin hepsi bilinen ad."""
    p = PARCA.findall(w)
    if len(p) > 1 and "".join(p) == w and not w.isupper() and w.lower() not in s and w.lower() not in OZEL:
        k = [x.lower() for x in p]
        if all(x == "i" or len(x) > 1 and (x in s or x in OZEL) for x in k) and not TURKCE.issuperset(k):
            return "".join(oku(x, s) for x in k)
    return None


def oku(w, s):
    """Ingilizce oldugu bilinen sozcuk."""
    k = w.lower()
    if k in AD:
        return w
    if k.endswith("'s") and k[:-2] in OZEL:
        return OZEL[k[:-2]] + "s"
    r = OZEL.get(k) or BAGLI.get(k)
    if r:
        return r
    if k in s:
        return sesle(k, s[k])
    if "'" in k:
        a, b = k.split("'", 1)
        return oku(a, s) + b
    return w


def ad_oku(m, s):
    """Dosya, site ve e-posta adinin parcalari."""
    m = re.sub(r"\bv(?=\d)", "sürüm ", re.sub(r"[-_]+", " ", m))
    return SOZ.sub(lambda x: oku(x[0], s) if guclu(x[0].lower(), s) else x[0], m).replace(".", " nokta ")


def uzanti_oku(u):
    if u[-1] in "34" and u[:-1].lower() == "mp":
        return "em pe " + ("üç" if u[-1] == "3" else "dört")
    return kisalt(u) or u.lower()


def site_oku(m, s):
    p = re.sub(r"(?i)^www\.", "", m).split(".")
    son = {"com": "kom", "io": "ay o", "ai": "ey ay", "dev": "dev", "tr": "te re", "app": "ep"}
    return " nokta ".join(son.get(x.lower(), x) if i else ad_oku(x, s) for i, x in enumerate(p))


def sira(m):
    d = {"I": 1, "V": 5, "X": 10}
    n = [d[c] for c in m]
    n = sum(-a if a < b else a for a, b in zip(n, n[1:] + [0]))
    if n % 10:
        return " ".join(x for x in (["", "on", "yirmi", "otuz"][n // 10], BIRLER[n % 10 - 1]) if x)
    return {10: "onuncu", 20: "yirminci", 30: "otuzuncu"}[n]


def birim(m):
    return f"{m[1]} {BIRIM[m[2].lower()]}"


def aralik(m):
    a, b = m[1], m[2]
    # Yil ve skor "ila" ile okunmaz.
    return f"{a} ila {b}" if int(a) < int(b) and not (len(a) == 4 == len(b)) else f"{a} {b}"


# Normallestiricinin harf harf ya da yanlis okudugu yazimlar.
KURAL = [
    (re.compile(r"\b(X{0,3}(?:IX|IV|V?I{0,3}))\.(?= ?(?:[A-ZÇĞİÖŞÜ][a-zçğıöşü]|yüzyıl))"), lambda m: sira(m[1]) if len(m[1]) > 1 else m[0]),
    (re.compile(r"\b(\d\d?)/(\d\d?)/(\d{4})\b"), r"\1.\2.\3"),
    (re.compile(r"(?i)\bv(?=\d+(?:\.\d+)* sürüm)"), ""),
    (re.compile(r"(?i)\b(?:(sürüm|version) )?v(?=\d+(?:\.\d+)*\b)"), lambda m: (m[1] or "sürüm") + " "),
    (re.compile(r"(?<=\d) ?[x×] ?(?=\d)"), " çarpı "),
    (re.compile(SAYI + r"km/(?:sa|s|h)\b"), r"saatte \1 kilometre"),
    (re.compile(r"(?i)\b" + SAYI + r"([kmg]b)/(?:sn|s)\b"), lambda m: "saniyede " + birim(m)),
    (re.compile(r"(?i)\b" + SAYI + r"([gmk]?hz|[kmgt]b|[kmg]bps|kwh?|mah|fps)\b"), birim),
    (re.compile(r"\b" + SAYI + r"(W)\b"), birim),
    (re.compile(r"\b(\d+(?:[.,]\d+)?)([pKGx])\b"), birim),
    (re.compile(r" ?°C\b"), " derece"),
    (re.compile(r"(?<=(?:bin|yon|yar) )[$€₺]"), lambda m: {"$": "dolar", "€": "avro", "₺": "lira"}[m[0]]),
    (re.compile(r"(?<![\w.,/-])(\d{1,4})[-–](\d{1,4})(?![\w/-]|[.,]\d)"), aralik),
    (re.compile(r"(?<=\d) ?/ ?(?=\d+[.,]\d)|(?<=[.,]\d)/(?=\d)|(?<=\d) / (?=\d)"), " bölü "),
    (re.compile(r"(?<=bayt)/(?=\d)"), " bölü "),
    (re.compile(r"(?<=[A-Za-z])-(?=\d)"), " "),
    (re.compile(r"\bAlt(?=\+)"), "alt"),
    (re.compile(r"\bF(?=\d\d?\b)"), "fe "),
    (re.compile(r"(?i)\bmp(?=[34]\b)"), "em pe "),
    (re.compile(r"\bX\b(?!\.)"), "iks"),
    (re.compile(r"(?<=[^\W\d_]{2})/(?=[^\W\d_]{2})"), " "),
    (re.compile(r"\bLtd\. ?Şti\b\.?"), "limited şirketi"),
    (re.compile(r"\bA\.Ş\."), "a şe"),
    (re.compile(r"\bT\.C\."), "te ce"),
    (re.compile(r"\bvs\."), "vesaire"),
    (re.compile(r"(?i)\bwi-fi\b"), "wifi"),
    (re.compile(r"(?i)\bt-shirt"), "tişört"),
    (re.compile(r"(?i)\bblu-ray\b"), "bluurey"),
    (re.compile(r"\.NET\b"), "dat net"),
    (re.compile(r"\bC#"), "si şarp"),
    (re.compile(r"\bC\+\+"), "si artı artı"),
]
EPOSTA = re.compile(r"\b([\w.+-]+)@((?:[\w-]+\.)+[A-Za-z]{2,})\b")
SITE = re.compile(r"(?i)\b(?:https?://)?((?:[\w-]+\.)+(?:com|net|org|io|dev|gov|edu|app|ai|tr))\b(?!\.\w)(?:/[^\s'’,;)]*)?")
DOSYA = re.compile(rf"(?i)(?<![\w.])([\w-]+(?:\.[\w-]+)*)\.({UZANTI})\b(?!\.?\w)")


def cumle(c, s):
    t = []
    for m in SOZ.finditer(c):
        w, ek = m[0], ""
        if "'" in w and w.lower() not in s:
            a, b = w.split("'", 1)
            if not (b.lower() == "s" and a.lower() in s):
                w, ek = a, "'" + b
        k = w.lower()
        kis = len(w) > 1 and w.isupper() and k not in OZEL and (k not in ING or kisalt(w))
        t.append((m.start(), w, ek, k, kis, w.isascii() and not kis and (k in s or k in OZEL or "'" in w)))
    n = len(t)
    cevrilir = [x[5] and guclu(x[3], s) for x in t]
    def islev(v):
        k = {t[i][3] for i in v if t[i][3] in ISLEV or "'" in t[i][1]}
        return 0 if k.isdisjoint(ACIK_ISLEV) and not any("'" in x for x in k) else len(k)

    bilinmeyen = sum(not x[5] for x in t)
    turkce = [x[3] for x in t if x[1] in AYIRAN or (x[3] in TURKCE or len(x[3]) == 1) and x[3] not in BAG]
    # "Time is money": Turkcede de olan "is", "on"... azinlikta ve ortadaysa.
    ortak = [x[3] in TURKCE or len(x[3]) == 1 for x in t]
    ing = islev(range(n)) > 1 and bilinmeyen * 5 <= n and AYIRAN.isdisjoint(turkce)
    ing = ing or n > 1 and any(cevrilir) and not bilinmeyen and not turkce and (islev(range(n)) or not ortak[-1] and sum(ortak) * 2 <= n)
    if c.isascii() and ing and not any(x[2] for x in t):
        cevrilir = [x[5] for x in t]
    else:
        # Bitisik sozcuk dizileri: sarki, film ve urun adlari Turkce cumlenin icinde kalir.
        i = 0
        while i < n:
            j = i
            while j + 1 < n and t[j][5] and t[j + 1][5] and t[j][1] not in AYIRAN and t[j + 1][1] not in AYIRAN and not t[j][2] and re.fullmatch(r"[ \d&-]+", c[t[j][0] + len(t[j][1]) : t[j + 1][0]]):
                j += 1
            dizi(t, cevrilir, i, j, islev)
            i = j + 1
    r, son = [], 0
    for (bas, w, ek, k, kis, _), cev in zip(t, cevrilir):
        r.append(c[son:bas])
        son = bas + len(w) + len(ek)
        yeni = None
        if cev:
            yeni = oku(w, s)
        elif w.isascii():
            yeni = bitisik(w, s)
            if not yeni and (kis or len(w) > 2 and not re.search("[aeiou]", k) and w.upper() in KISA or k in ("pdf", "usb", "html", "xml", "css")):
                yeni = kisalt(w)
        # Modelin abecesinde q, w, x yok: atlanmasin.
        r.append(yeni or (w if len(w) == 1 else w.translate(QWX)))
        r.append(ek)
    return "".join(r) + c[son:]


QWX = str.maketrans({"q": "k", "w": "v", "x": "ks", "Q": "K", "W": "V", "X": "Ks"})


def dizi(t, cev, i, j, islev):
    """t[i..=j] icinde Ingilizce oldugu komsularindan anlasilanlari isaretler."""
    buyuk = lambda x: len(t[x][1]) > 1 and t[x][1][0].isupper() and t[x][3] not in TURKCE
    if islev(range(i, j + 1)) > 1:
        # Uctaki Turkce sozcukler ("ve", "var") cumlenindir.
        while i < j and t[i][3] in TURKCE and t[i][3] not in ISLEV:
            i += 1
        while i < j and t[j][3] in TURKCE and t[j][3] not in ISLEV:
            j -= 1
        cev[i : j + 1] = [True] * (j + 1 - i)
        return
    for x in range(i, j + 1):
        if t[x][3] in ACIK_ISLEV and buyuk(x) and (x > i and buyuk(x - 1) or x < j and buyuk(x + 1)):
            cev[x] = True
    # "Daft Punk": ikisi de Ingilizce sozlukte olan ozel ad.
    for x in range(i, j):
        if buyuk(x) and buyuk(x + 1):
            cev[x] = cev[x + 1] = True
    for yon, sira_ in ((1, range(i, j + 1)), (-1, range(j, i - 1, -1))):
        son = None
        for x in sira_:
            if cev[x] or son is not None and buyuk(x):
                if son is not None:
                    for y in range(son + yon, x, yon):
                        cev[y] = cev[y] or t[y][3] not in TURKCE or t[y][3] == "of"
                cev[x], son = True, x
            elif t[x][3] not in BAG or son is None or abs(x - son) > 2:
                son = None


def cevir(metin, s):
    sakli = []

    def sakla(m):
        # Hazir okunuslar bir daha cevrilmesin.
        sakli.append(m)
        return chr(0xE000 + len(sakli) - 1)

    c = metin.translate({0x2019: "'", 0x2018: "'", **{x: " " for x in range(0xE000, 0xF900)}})
    c = EPOSTA.sub(lambda m: sakla(re.sub("_+", " alt çizgi ", m[1]).replace(".", " nokta ").replace("-", " tire ").translate(QWX) + " et " + site_oku(m[2], s)), c)
    c = SITE.sub(lambda m: sakla(site_oku(m[1], s)), c)
    c = DOSYA.sub(lambda m: sakla(f"{ad_oku(m[1], s)} nokta {uzanti_oku(m[2])}"), c)
    for r, y in KURAL:
        c = r.sub(y, c)
    c = "".join(cumle(x, s) for x in re.split(r"(?<=[.!?…])(?=\s)", c))
    return re.sub("[\ue000-\uf8ff]", lambda m: sakli[ord(m[0]) - 0xE000], c)


def main():
    cikis = os.fdopen(os.dup(1), "wb")
    # Kitapliklarin yazdigi satirlar ses akisina karismasin.
    os.dup2(2, 1)
    os.environ["HF_HUB_OFFLINE"] = "1"
    import gc, queue, threading

    # Yuklenirken ayrilan binlerce nesneyi cop toplayici bosuna tarar.
    gc.disable()
    import numpy as np
    import torch

    torch.set_num_threads(max(1, min(4, (os.cpu_count() or 4) // 2)))
    import ema_lightning.api as api

    api.hf_hub_download = lambda _, ad: os.path.join(KOK, ad)
    s = sozluk(os.path.join(KOK, "cmudict.dict"))
    ema = api.EMA(device="cpu")
    # Yigin olcumu (yeni bilgisayarda uzun surer) gereksiz: cumleler tek tek gelir.
    ema._batch_size = 1
    gc.enable()
    gc.freeze()

    isler, kilit = queue.SimpleQueue(), threading.Lock()
    son, akis = 0, None

    def oku():
        nonlocal son
        for ham in sys.stdin.buffer:
            no, _, metin = ham.decode("utf-8", "ignore").partition(" ")
            with kilit:
                son = int(no)
                if akis:
                    akis.cancel()
            isler.put((son, metin.strip()))
        isler.put(None)

    def yolla(no, n, pcm=b""):
        cikis.write(struct.pack("<II", no, n) + pcm)
        cikis.flush()

    threading.Thread(target=oku, daemon=True).start()
    cikis.write(b"EMA2")
    cikis.flush()
    while is_ := isler.get():
        no, metin = is_
        sonuc = 0
        try:
            if metin and no == son:
                yeni = ema.stream(cevir(metin, s), seed=7)
                with kilit:
                    akis = yeni
                    if no != son:
                        akis.cancel()
                for p in yeni:
                    yolla(no, 2 * len(p), (np.clip(p, -1, 1) * 32767).astype("<i2").tobytes())
        except Exception as e:
            sonuc = HATA
            print("ema:", type(e).__name__, file=sys.stderr)
        yolla(no, sonuc)


if __name__ == "__main__":
    main()
