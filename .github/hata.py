"""Dusen testlerin ve derleme hatalarinin ozetini GitHub sayfasina yazar."""
import re
import sys

s = open(sys.argv[1], encoding="utf-8", errors="replace").read()
satirlar = re.findall(r"^test .* FAILED$|^error.*(?:\n .*){0,4}|^thread '.*panicked at.*\n.*(?:\n +(?:left|right): .*){0,2}", s, re.M)
# Testlerin bilerek urettigi, yakalanan panik.
satirlar = [x for x in satirlar if "süreç kesildi" not in x]
ozet = "\n".join(dict.fromkeys(satirlar))[:3500] or s[-1500:]
sys.stdout.buffer.write(("::error::" + ozet.replace("%", "%25").replace("\r", "").replace("\n", "%0A") + "\n").encode())
