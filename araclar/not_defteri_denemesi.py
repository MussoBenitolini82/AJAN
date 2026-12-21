"""Gercek deneme: ajan.exe mcp uzerinden Not Defteri. Yalniz kendi olusturdugu bos dosyayi kullanir.
Sahibi basindayken elle calistirilir. Ekrandaki baska metni basmaz."""
import pathlib, tempfile, json, subprocess, sys, threading, queue, time, re
sys.stdout.reconfigure(encoding="utf8", line_buffering=True)
DOSYA = "ajan-deneme.txt"
METIN = "Çığ düştü, şöför İzmir'e ğüöı (a+b)=7; deneme satırı."
p = subprocess.Popen([sys.argv[1], "mcp", "--mod", "surus", "--uygulama", "notepad"],
                     stdin=subprocess.PIPE, stdout=subprocess.PIPE, encoding="utf8")
q = queue.Queue()
threading.Thread(target=lambda: [q.put(json.loads(l)) for l in p.stdout], daemon=True).start()
n = 0
def iste(m, par, sure=30):
    global n
    n += 1
    p.stdin.write(json.dumps({"jsonrpc": "2.0", "id": n, "method": m, "params": par}) + "\n"); p.stdin.flush()
    while True:
        r = q.get(timeout=sure)
        if r.get("id") == n:
            return r
ekran = None
a_yazdir = "--yaz" not in sys.argv
def arac(ad, /, sure=30, **a):
    global ekran
    if ad in ("yaz", "tus", "tikla"):
        a["ekran_id"] = ekran
    t = time.perf_counter()
    r = iste("tools/call", {"name": ad, "arguments": a}, sure)["result"]
    ms = (time.perf_counter() - t) * 1000
    s = "\n".join(c.get("text", "") for c in r["content"])
    m = re.search(r"ekran_id\D{0,4}(\d+)", s)
    if m: ekran = int(m[1])
    gor = sum(len(c.get("data", "")) for c in r["content"]) // 1024
    if a_yazdir or r.get("isError"): print(f"{ad:12} {ms:6.0f} ms  hata={r.get('isError')}  goruntu={gor} KB  | {s.splitlines()[0][:150]}")
    return s, r.get("isError")
def baslik(s): return s.splitlines()[0]
def kendi():
    """Her tustan once: onde yalniz kendi dosyamiz olmali."""
    s, h = arac("ekrani_gor")
    if h or DOSYA not in baslik(s): dur("onde deneme dosyasi yok")
    return s
def dur(neden):
    print("DURDU:", neden); p.stdin.close(); p.wait(5); sys.exit(1)
try:
    iste("initialize", {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "t", "version": "1"}})
    p.stdin.write('{"jsonrpc":"2.0","method":"notifications/initialized"}\n'); p.stdin.flush()
    yol = pathlib.Path(tempfile.mkdtemp()) / DOSYA
    yol.write_text("", encoding="utf8")
    subprocess.Popen(["notepad.exe", str(yol)])
    son = time.time() + 10
    while True:
        time.sleep(0.4); s, h = arac("ekrani_gor")
        if not h and DOSYA in baslik(s): break
        if time.time() > son: dur("deneme dosyasi one gelmedi")
    time.sleep(0.5); kendi()
    metinler = [METIN, "ĞÜŞİÖÇ ğüşıöç Iİıi; a+b=7? (x) !'", "e-posta: ad@ornek.com 5€ #1 [a] {b} \\ | ~", "Merhaba 😀 dünya", "aaaa bbbb    cccc"] * (1 if "--yaz" in sys.argv else 2)
    iyi = 0
    for m in metinler:
        s, h = arac("yaz", metin=m)
        if h: dur("yazilamadi")
        s = kendi(); tamam = '="' + m.replace("\\", "\\\\") + '"' in s or '="' + m + '"' in s; iyi += tamam
        if not tamam and "--kisa" not in sys.argv: print("  BEKLENEN", m, "\n  OKUNAN  ", [l for l in s.splitlines() if "odakta" in l])
        arac("tus", tuslar="ctrl+a"); kendi(); arac("tus", tuslar="delete"); kendi()
    print(f"dogru metin: {iyi}/{len(metinler)}")
    if "--yaz" in sys.argv: sys.exit(0)
    print(">>> SIMDI ONAY PENCERESI CIKACAK: once 'Vazgec' bas")
    s, h = arac("tus", sure=90, tuslar="ctrl+w"); print("reddedilince yapilmadi:", h)
    for _ in range(40):  # kullanicinin duraklatmasi gecsin
        if "duraklat" not in iste("tools/call", {"name": "durum", "arguments": {}})["result"]["content"][0]["text"]: break
        time.sleep(0.3)
    kendi()
    print(">>> IKINCI ONAY: bu kez 'Izin ver' bas")
    s, h = arac("tus", sure=90, tuslar="ctrl+w"); print("onaylaninca yapildi:", not h)
finally:
    try: p.stdin.close(); p.wait(5)
    except Exception: p.kill()
