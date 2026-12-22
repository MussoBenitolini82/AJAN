// Sayfanin kendi betiklerinden ayri (yalitilmis) dunyada calisir: sayfa bu islevleri ve prototipleri degistiremez.
// Yine de DOM sayfanindir: form alanlari form.parentNode gibi adlari ezebilir, o yuzden prototip okuyucusu kullanilir.
// Alan degeri burada kendiliginden okunmaz; hangisinin gizli oldugunu Rust secer, `degerler` yalniz sorulani verir.
(() => {
  const oku = (p, k) => Object.getOwnPropertyDescriptor(p, k).get;
  const ustG = oku(Node.prototype, 'parentNode');
  const adG = oku(Element.prototype, 'localName');
  const formOge = oku(HTMLFormElement.prototype, 'elements');
  const etiket = e => adG.call(e);
  const nit = (e, a) => Element.prototype.getAttribute.call(e, a) || '';
  const ust = e => { const p = ustG.call(e); return p instanceof ShadowRoot ? p.host : p; };
  const sade = (s, n) => String(s || '').slice(0, 4000).replace(/\s+/g, ' ').trim().slice(0, n);
  const yazi = (e, n) => e instanceof HTMLElement ? sade(e.innerText, n) : '';
  const SEC = 'a[href],button,input,select,textarea,summary,[contenteditable=""],[contenteditable="true" i],' +
    '[contenteditable="plaintext-only" i],[onclick],' +
    ['button', 'link', 'tab', 'menuitem', 'menuitemcheckbox', 'menuitemradio', 'checkbox', 'switch', 'radio', 'combobox',
      'option', 'treeitem', 'textbox', 'searchbox', 'slider', 'spinbutton'].map(r => `[role=${r}]`).join(',');
  const ROL = {
    button: 'button', link: 'link', tab: 'tab', menuitem: 'menuitem', menuitemcheckbox: 'menuitem', menuitemradio: 'menuitem',
    checkbox: 'checkbox', switch: 'checkbox', radio: 'radio', combobox: 'combobox', option: 'menuitem', treeitem: 'row',
    textbox: 'field', searchbox: 'field', slider: 'slider', spinbutton: 'field'
  };
  const DUGME = ['submit', 'button', 'reset', 'image'];
  const CERCEVE = ['iframe', 'frame', 'object', 'embed', 'fencedframe'];
  let liste = [], kume = new Set();
  // Bir kez gizli gorulen alan, sayfa turunu degistirse ya da ogeyi yenilese de gizli kalir.
  const sakli = new WeakSet(), sakliAd = new Set();

  const tip = e => {
    const t = etiket(e);
    if (t === 'input') return e.type;
    if (t === 'textarea' || t === 'select') return t;
    return e.isContentEditable && !(ust(e) && ust(e).isContentEditable) ? 'duzen' : '';
  };
  // Sayfanin soyledigi rol degil, ogenin gercekte oldugu sey.
  const dogal = e => {
    const t = etiket(e), y = tip(e);
    if (t === 'input') return DUGME.includes(y) ? 'button' : y === 'checkbox' || y === 'radio' ? y : y === 'range' ? 'slider' : 'field';
    if (t === 'select') return 'combobox';
    if (t === 'a' && nit(e, 'href')) return 'link';
    return t === 'textarea' || y === 'duzen' && t !== 'button' && t !== 'summary' ? 'field' : 'button';
  };
  const gorunur = e => {
    if (!e.checkVisibility({ checkOpacity: true, checkVisibilityCSS: true, opacityProperty: true, visibilityProperty: true })) return false;
    const r = e.getBoundingClientRect();
    return r.width >= 4 && r.height >= 4 && r.right + scrollX > 0 && r.bottom + scrollY > 0;
  };
  // Alanlarin ve listelerin icerigi disindaki yazi; `hepsi` degilse yalniz gozle gorulen.
  const duzYazi = (kok, sinir, hepsi) => {
    let m = '', son = null, kalan = 20000;
    const goren = new Map();
    const w = document.createTreeWalker(kok, NodeFilter.SHOW_ELEMENT | NodeFilter.SHOW_TEXT, n => {
      if (n.nodeType === 3) return NodeFilter.FILTER_ACCEPT;
      const atla = ['script', 'style', 'noscript', 'template', 'textarea', 'select'].includes(etiket(n)) || n.isContentEditable;
      return atla ? NodeFilter.FILTER_REJECT : NodeFilter.FILTER_SKIP;
    });
    for (let n = w.nextNode(); n && m.length < sinir && --kalan > 0; n = w.nextNode()) {
      const p = ust(n);
      if (!n.data.trim() || !p || p.nodeType !== 1) continue;
      let g = goren.get(p);
      if (!g) {
        let b = p;
        while (ust(b) && ust(b).nodeType === 1 && /^(inline|contents)$/.test(getComputedStyle(b).display)) b = ust(b);
        goren.set(p, g = { blok: b, var: hepsi || gorunur(getComputedStyle(p).display === 'contents' ? b : p) });
      }
      if (!g.var) continue;
      m += (son && son !== g.blok ? '\n' : '') + n.data.replace(/\s+/g, ' ');
      son = g.blok;
    }
    return m.slice(0, sinir);
  };
  const derin = (x, y) => {
    let e = document.elementFromPoint(x, y);
    while (e && e.shadowRoot) {
      const i = e.shadowRoot.elementFromPoint(x, y);
      if (!i || i === e) break;
      e = i;
    }
    return e;
  };
  // Noktaya basilinca is yapacak oge gercekten `e` mi?
  const vurur = (e, x, y) => {
    const ilk = derin(x, y);
    // Cerceveye dusen tiklama o sayfanin olur; icinde ne oldugu bilinmez.
    if (ilk && CERCEVE.includes(etiket(ilk))) return false;
    for (let n = ilk; n && n.nodeType === 1; n = ust(n)) {
      if (n === e) return true;
      if (etiket(n) === 'label' && n.control === e) return true;
      if (kume.has(n) || n.matches(SEC)) return false;
    }
    return false;
  };
  const nokta = e => {
    const v = [];
    for (const r of [...e.getClientRects()].slice(0, 3)) {
      const x0 = Math.max(r.left, 0), y0 = Math.max(r.top, 0), x1 = Math.min(r.right, innerWidth), y1 = Math.min(r.bottom, innerHeight);
      if (x1 - x0 < 2 || y1 - y0 < 2) continue;
      for (const [a, b] of [[.5, .5], [.25, .5], [.75, .5], [.5, .25], [.5, .75]]) v.push([x0 + (x1 - x0) * a, y0 + (y1 - y0) * b]);
    }
    const p = v.find(([x, y]) => vurur(e, x, y));
    if (p || !v.length) return p || null;
    const c = v.some(([x, y]) => { const n = derin(x, y); return n && CERCEVE.includes(etiket(n)) && e.contains(n); });
    return c ? 'cerceve' : 'ortulu';
  };

  const adlar = e => {
    const v = [], ekle = s => { s = sade(s, 200); if (s && !v.includes(s)) v.push(s); };
    const y = tip(e), alan = ['field', 'combobox', 'checkbox', 'radio', 'slider'].includes(dogal(e));
    if (!alan) ekle(yazi(e, 200));
    if (DUGME.includes(y) && etiket(e) === 'input') { ekle(nit(e, 'value')); ekle(nit(e, 'alt')); }
    if (e.labels) for (const l of [...e.labels].slice(0, 3)) ekle(duzYazi(l, 200, true));
    if (etiket(e) === 'label') ekle(yazi(e, 200));
    for (const id of nit(e, 'aria-labelledby').split(/\s+/).filter(Boolean).slice(0, 4)) {
      const l = e.getRootNode().getElementById(id);
      if (l) ekle(yazi(l, 200));
    }
    ekle(nit(e, 'aria-label'));
    if (alan) ekle(nit(e, 'placeholder') || nit(e, 'aria-placeholder'));
    ekle(nit(e, 'title'));
    if (!alan) for (const i of [...e.querySelectorAll('img[alt],svg title')].slice(0, 2)) ekle(nit(i, 'alt') || i.textContent);
    return v;
  };
  // Alanin hemen onundeki yazi; araya baska bir alan girdiyse yazi onundur.
  const yakin = e => {
    for (let n = e, i = 0; n && n !== document.body && i < 3; n = ust(n), i++) {
      for (let o = n.previousSibling, k = 0; o && k < 8; o = o.previousSibling, k++) {
        if (o.nodeType === 1 && (o.matches('input,select,textarea') || o.querySelector('input,select,textarea'))) return '';
        const s = o.nodeType === 3 ? sade(o.data, 80) : o.nodeType === 1 ? yazi(o, 80) : '';
        if (s) return s;
      }
    }
    return '';
  };
  const aciklama = e => nit(e, 'aria-describedby').split(/\s+/).filter(Boolean).slice(0, 3)
    .map(id => e.getRootNode().getElementById(id)).filter(Boolean).map(l => yazi(l, 80)).join(' ');
  const maskeli = e => !['', 'none', undefined].includes(getComputedStyle(e).webkitTextSecurity);
  const kod = e => (nit(e, 'name') + ' ' + nit(e, 'id')).trim();
  const sakla = e => { sakli.add(e); if (kod(e)) sakliAd.add(kod(e)); };

  // Onay beklerken formdaki degerler degisti mi? Disari yalniz tuzlu ozet cikar, deger cikmaz.
  const ozet = (n, tuz) => {
    const e = etiket(n) === 'label' ? n.control || n : n, f = e.form || e.closest('form');
    const v = f ? [...formOge.call(f), ...f.querySelectorAll('[contenteditable]')]
      : liste.map(x => etiket(x) === 'label' ? x.control || x : x);
    let a = 0xdeadbeef ^ tuz, b = 0x41c6ce57 ^ tuz, dolu = false;
    const kat = s => {
      for (let i = 0; i < s.length; i++) {
        const c = s.charCodeAt(i);
        a = Math.imul(a ^ c, 2654435761); b = Math.imul(b ^ c, 1597334677);
      }
      a = Math.imul(a ^ 0xffff, 2654435761); b = Math.imul(b ^ 0xffff, 1597334677);
    };
    for (const x of v.slice(0, 500)) {
      const y = tip(x);
      if (!y || y === 'hidden' || DUGME.includes(y)) continue;
      const s = y === 'checkbox' || y === 'radio' ? String(x.checked)
        : y === 'select' ? [...x.selectedOptions].map(o => o.value + '\n' + o.label).join('\n')
        : y === 'file' ? [...x.files].map(d => d.name + d.size).join('\n')
        : y === 'duzen' ? x.innerText : x.value;
      dolu = dolu || !!String(s).trim() && !['checkbox', 'radio', 'select'].includes(y);
      kat(y + ' ' + kod(x)); kat(String(s));
    }
    a = Math.imul(a ^ (a >>> 16), 2246822507) ^ Math.imul(b ^ (b >>> 13), 3266489909);
    b = Math.imul(b ^ (b >>> 16), 2246822507) ^ Math.imul(a ^ (a >>> 13), 3266489909);
    return { form: (a >>> 0).toString(16) + '-' + (b >>> 0).toString(16), dolu };
  };
  const odakta = () => {
    let e = document.activeElement;
    while (e && e.shadowRoot && e.shadowRoot.activeElement) e = e.shadowRoot.activeElement;
    return e;
  };

  // `n`: listedeki oge. Gorunmez onay kutusu etiketiyle temsil edilir.
  const anlat = n => {
    const e = etiket(n) === 'label' ? n.control || n : n;
    const y = tip(e), d = dogal(e), a = adlar(e), r = n.getBoundingClientRect();
    if (!a.length && n !== e) a.push(yazi(n, 200));
    const alan = d === 'field' || d === 'combobox';
    const s = {
      rol: ROL[nit(e, 'role').trim().split(/\s+/)[0]] || d, dogal: d, ad: a, tip: y, oto: nit(e, 'autocomplete'),
      kod: nit(e, 'name') + ' ' + nit(e, 'id'), maske: false, rakam: false, uz: -1,
      acik: !(e.disabled || nit(e, 'aria-disabled') === 'true'), salt: !!(alan && e.readOnly), odak: odakta() === e,
      isaret: y === 'checkbox' || y === 'radio' ? e.checked : /^(true|false)$/.test(nit(e, 'aria-checked')) ? nit(e, 'aria-checked') === 'true' : null,
      git: '', adres: '', yakin: '', sakli: false, sec: [], r: [r.x, r.y, r.width, r.height].map(Math.round),
      ic: r.bottom > 0 && r.right > 0 && r.top < innerHeight && r.left < innerWidth
    };
    if (alan) {
      s.maske = maskeli(e);
      if (y === 'password' || s.maske) sakla(e);
      s.sakli = sakli.has(e) || !!kod(e) && sakliAd.has(kod(e));
      s.rakam = /^(numeric|decimal|tel)$/.test(nit(e, 'inputmode')) || y === 'number' || y === 'tel';
      s.uz = typeof e.maxLength === 'number' ? e.maxLength : -1;
      const k = yakin(e);
      if (!a.length && k) a.push(k);
      // Ipucu "Yaziniz" dese de yanindaki "Sifre" yazisi alanin ne oldugunu soyler.
      s.yakin = sade(k + ' ' + aciklama(e), 200);
    }
    if (y === 'select') s.sec = [...e.options].slice(0, 12).map(o => sade(o.label, 60));
    if (d === 'link') { try { const u = new URL(e.href); s.git = /^https?:$/.test(u.protocol) ? u.hostname : u.protocol; s.adres = u.href; } catch { } }
    return s;
  };
  const uygun = e => {
    if (etiket(e) === 'form') return false;
    const y = tip(e);
    return !(etiket(e) === 'input' && (y === 'hidden' || y === 'file'));
  };
  const yer = () => location.href.split('#')[0];
  const sayfa = () => ({ url: location.href, yer: yer(), baslik: sade(document.title, 300), hazir: document.readyState });
  const al = no => { const n = liste[no - 1]; return n && n.isConnected ? n : null; };

  return {
    oku(sinir) {
      const adaylar = [], gorulen = new Set();
      let cerceve = 0, kalan = 30000;
      const gez = kok => {
        for (const e of kok.querySelectorAll('*')) {
          if (--kalan < 0) return;
          const t = etiket(e);
          if (CERCEVE.includes(t)) { if (gorunur(e)) cerceve++; continue; }
          if (e.shadowRoot) gez(e.shadowRoot);
          if (e.matches(SEC)) {
            if (!uygun(e)) continue;
            // Ic ice duzenlenebilir alanin yalniz distaki kutusu.
            if (e.isContentEditable && tip(e) === '' && dogal(e) === 'button' && etiket(e) !== 'button') continue;
            if (gorunur(e)) adaylar.push(e);
            else if (e.labels && e.labels.length && (e.type === 'checkbox' || e.type === 'radio')) {
              const l = [...e.labels].find(gorunur);
              if (l && !gorulen.has(l)) { gorulen.add(l); adaylar.push(l); }
            }
          } else if (t !== 'label' && t !== 'html' && t !== 'body' && e instanceof HTMLElement && getComputedStyle(e).cursor === 'pointer') {
            // Tiklama isini betikle alan kutu: imleci el olan en distaki oge.
            const u = ust(e);
            if (u && u.nodeType === 1 && getComputedStyle(u).cursor !== 'pointer' && !e.closest(SEC) && !e.querySelector(SEC) && gorunur(e)) adaylar.push(e);
          }
        }
      };
      gez(document);
      const toplam = adaylar.length;
      const icte = e => { const r = e.getBoundingClientRect(); return r.bottom > 0 && r.top < innerHeight && r.right > 0 && r.left < innerWidth; };
      if (toplam > sinir) {
        const once = new Set(adaylar.filter(icte).slice(0, sinir));
        for (const e of adaylar) { if (once.size >= sinir) break; once.add(e); }
        liste = adaylar.filter(e => once.has(e));
      } else liste = adaylar;
      kume = new Set(liste);
      const ogeler = liste.map(n => {
        const s = anlat(n);
        s.ortulu = s.ic && typeof nokta(n) === 'string' && s.acik;
        return s;
      });
      const yazilar = [];
      for (const e of document.querySelectorAll('h1,h2,h3,[role=heading],[role=alert],[role=status],[role=dialog],[aria-live]')) {
        if (yazilar.length >= 12) break;
        const m = gorunur(e) ? yazi(e, 200) : '';
        if (m && !yazilar.includes(m)) yazilar.push(m);
      }
      return { ...sayfa(), ogeler, yazilar, cerceve, toplam, gizli: document.visibilityState !== 'visible' };
    },
    metin(sinir) { return document.body ? duzYazi(document.body, sinir, false) : ''; },
    // Rust gizli saymadigi alanlarin numarasini verir; tur arada degistiyse yine verilmez.
    degerler(nolar) {
      return nolar.map(no => {
        const n = al(no);
        if (!n) return null;
        const y = tip(n);
        if (y === 'password' || sakli.has(n) || kod(n) && sakliAd.has(kod(n))) return null;
        if (y === 'select') return sade([...n.selectedOptions].map(o => o.label).join(', '), 200);
        if (y === 'duzen') return yazi(n, 200);
        return sade(n.value, 200);
      });
    },
    // Degeri kart ya da anahtar cikan alanlar.
    sakla(nolar) { for (const no of nolar) { const n = al(no); if (n) sakla(n); } return true; },
    hedef(no, kaydir, tuz) {
      const n = al(no);
      if (!n) return { ...sayfa(), yok: true };
      if (kaydir) n.scrollIntoView({ block: 'center', inline: 'nearest', behavior: 'instant' });
      const s = { ...sayfa(), oge: anlat(n), gorunur: gorunur(n), ...ozet(n, tuz) };
      const p = nokta(n);
      s.ortulu = p === 'ortulu';
      s.cerceve = p === 'cerceve';
      s.nokta = Array.isArray(p) ? p : null;
      return s;
    },
    uzerinde(no, x, y) {
      const n = al(no);
      return !!n && vurur(n, x, y) && (n.matches(':hover') || (etiket(n) !== 'label' && !!n.labels && [...n.labels].some(l => l.matches(':hover'))));
    },
    odak(tuz) {
      const e = odakta(), s = sayfa();
      if (e && CERCEVE.includes(etiket(e))) return { ...s, cerceve: true };
      if (!e || e === document.body || e === document.documentElement) return { ...s, belge: true };
      const o = { ...s, oge: anlat(e), sira: liste.indexOf(e) + 1, ...ozet(e, tuz) };
      const f = e.form || e.closest('form');
      if (f && tip(e) !== 'textarea' && tip(e) !== 'duzen') {
        // form.elements resimli dugmeyi saymaz; disaridan form= ile baglanan da sirasiyla burada bulunur.
        const b = [...f.getRootNode().querySelectorAll('button,input')].find(x => x.form === f && (x.type === 'submit' || x.type === 'image'));
        if (b) o.gonderen = anlat(b);
        else o.belirsiz = dogal(e) !== 'button' && tip(e) !== 'search' && nit(f, 'role') !== 'search';
      }
      return o;
    },
    odakla(no) {
      const n = al(no);
      if (!n) return null;
      n.focus({ preventScroll: true });
      if (odakta() !== n) return null;
      if (tip(n) === 'duzen') getSelection().selectAllChildren(n); else if (n.select) n.select();
      return tip(n);
    },
    odaktaki(no) { const n = al(no); return n && odakta() === n ? tip(n) : null; },
    // Tarih, renk gibi yazilamayan alanlar ve acilir liste.
    ata(no, metin) {
      const n = al(no);
      if (!n) return false;
      if (tip(n) === 'select') {
        const k = s => sade(s, 200).toLocaleLowerCase('tr'), v = [...n.options];
        const o = v.find(o => sade(o.label, 200) === sade(metin, 200)) || v.find(o => k(o.label) === k(metin));
        if (!o || o.disabled) return false;
        n.value = o.value;
        if (n.selectedOptions[0] !== o) n.selectedIndex = v.indexOf(o);
      } else {
        const once = n.value;
        n.value = metin;
        if (n.value !== metin) { n.value = once; return false; }
      }
      n.dispatchEvent(new Event('input', { bubbles: true, composed: true }));
      n.dispatchEvent(new Event('change', { bubbles: true }));
      return true;
    },
    ayni(no, metin) {
      const n = al(no);
      if (!n) return null;
      const k = s => String(s).replace(/\s+/g, ' ').trim();
      return k(tip(n) === 'duzen' ? n.innerText : n.value) === k(metin);
    }
  };
})()
